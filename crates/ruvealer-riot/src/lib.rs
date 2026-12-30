//! Riot Client local & remote API adapter implementing `MatchEvents` & `MatchCommands`.
//!
//! Reads the Riot Client lockfile to authenticate against local (`127.0.0.1`)
//! and authorized VALORANT shard endpoints (`glz`, `pd`, `shared`).

mod config;
mod dto;
mod error;
mod services;
mod storage;
mod transport;

use config::{AppPaths, RiotConfig};
use error::RiotError;
use ruvealer_core::{
    Connection, DisplayMode, HistoryState, Match, MatchCommands, MatchEvents, Update,
};
use services::LiveSession;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};
use storage::DisplayModeWatcher;
use transport::RiotClient;

enum SourceCmd {
    RefreshHistory,
    HydrateMatchRanks(String),
}

/// Blocking event stream fed by the background Riot session supervisor.
pub struct RiotEvents {
    rx: Receiver<Update>,
}

impl MatchEvents for RiotEvents {
    fn next_update(&mut self) -> Option<Update> {
        let first = self.rx.recv().ok()?;
        Some(self.rx.try_iter().last().unwrap_or(first))
    }
}

/// Non-blocking command handle waking the background Riot supervisor immediately.
pub struct RiotCommands {
    commands: Arc<Mutex<VecDeque<SourceCmd>>>,
    wake_tx: Arc<Mutex<Option<Sender<()>>>>,
}

impl RiotCommands {
    fn enqueue(&self, cmd: SourceCmd) {
        self.commands.lock().unwrap().push_back(cmd);
        if let Some(wake) = self.wake_tx.lock().unwrap().as_ref() {
            let _ = wake.send(());
        }
    }
}

impl MatchCommands for RiotCommands {
    fn request_history(&self) {
        self.enqueue(SourceCmd::RefreshHistory);
    }

    fn request_match_ranks(&self, match_id: &str) {
        self.enqueue(SourceCmd::HydrateMatchRanks(match_id.to_owned()));
    }
}

/// Entrypoint spawning the background Riot session supervisor thread.
/// The thread exits cleanly once `RiotEvents` is dropped.
pub struct RiotSource;

impl RiotSource {
    pub fn start() -> (RiotEvents, RiotCommands) {
        let (tx, rx) = channel();
        let commands = Arc::new(Mutex::new(VecDeque::new()));
        let wake_tx = Arc::new(Mutex::new(None));
        let (cmd_queue, wake_slot) = (commands.clone(), wake_tx.clone());
        let paths = AppPaths::from_env();
        let cfg = RiotConfig::default();

        thread::Builder::new()
            .name("riot-session".into())
            .spawn(move || supervise(&tx, &cmd_queue, &wake_slot, &paths, cfg))
            .expect("failed to start Riot session thread");

        (RiotEvents { rx }, RiotCommands { commands, wake_tx })
    }
}

struct SnapshotSink<'a> {
    tx: &'a Sender<Update>,
    last: Option<Update>,
}

impl SnapshotSink<'_> {
    /// Publishes an update only when it differs from the previous snapshot.
    /// Returns `false` once the receiver has been dropped.
    fn send(&mut self, update: Update) -> bool {
        if self.last.as_ref() == Some(&update) {
            return true;
        }
        self.last = Some(update.clone());
        self.tx.send(update).is_ok()
    }

    fn last_game(&self) -> Match {
        self.last
            .as_ref()
            .map(|u| u.game.clone())
            .unwrap_or_default()
    }

    fn last_history(&self) -> HistoryState {
        self.last
            .as_ref()
            .map(|u| u.history.clone())
            .unwrap_or_default()
    }

    fn last_display_mode(&self) -> DisplayMode {
        self.last
            .as_ref()
            .map(|u| u.display_mode)
            .unwrap_or_default()
    }
}

fn supervise(
    tx: &Sender<Update>,
    commands: &Mutex<VecDeque<SourceCmd>>,
    wake_slot: &Mutex<Option<Sender<()>>>,
    paths: &AppPaths,
    cfg: RiotConfig,
) {
    let mut sink = SnapshotSink { tx, last: None };
    let mut offline_display = DisplayModeWatcher::new(&paths.valorant_config, None);
    loop {
        let client = match RiotClient::connect(paths, &cfg) {
            Ok(client) => Arc::new(client),
            Err(err) => {
                let update = Update {
                    game: Match::default(),
                    connection: err.to_connection(),
                    history: HistoryState::Idle,
                    display_mode: offline_display.poll(),
                };
                if !sink.send(update) {
                    return;
                }
                thread::sleep(cfg.reconnect_delay);
                continue;
            }
        };

        let (wake_tx, wake_rx) = channel();
        *wake_slot.lock().unwrap() = Some(wake_tx.clone());
        let mut session = LiveSession::new(client, paths.clone(), cfg, wake_tx);
        let mut consecutive_failures = 0u32;
        let mut need_tick = true;

        loop {
            while let Some(cmd) = commands.lock().unwrap().pop_front() {
                need_tick = true;
                match cmd {
                    SourceCmd::RefreshHistory => session.request_history(),
                    SourceCmd::HydrateMatchRanks(id) => session.request_match_ranks(id),
                }
            }

            let display_mode = session.display_mode();
            if need_tick || session.fetch_due() {
                need_tick = false;
                match session.tick() {
                    Ok((game, delay)) => {
                        consecutive_failures = 0;
                        let update = Update {
                            game,
                            connection: Connection::Connected,
                            history: session.history_state(),
                            display_mode,
                        };
                        if !sink.send(update) {
                            return;
                        }
                        if wait_or_wake(&wake_rx, commands, delay.min(cfg.display_mode_poll)) {
                            need_tick = true;
                        }
                    }
                    Err(err @ (RiotError::ClientClosed | RiotError::GameClosed)) => {
                        sink.send(Update {
                            game: Match::default(),
                            connection: err.to_connection(),
                            history: HistoryState::Idle,
                            display_mode: offline_display.poll(),
                        });
                        break;
                    }
                    Err(err) => {
                        consecutive_failures += 1;
                        if consecutive_failures >= 3 {
                            let update = Update {
                                game: sink.last_game(),
                                connection: err.to_connection(),
                                history: sink.last_history(),
                                display_mode,
                            };
                            if !sink.send(update) {
                                return;
                            }
                        }
                        if consecutive_failures >= 20 {
                            break;
                        }
                        let wait = match err {
                            RiotError::RateLimited(wait) => wait.min(Duration::from_secs(30)),
                            _ => cfg.reconnect_delay,
                        };
                        thread::sleep(wait);
                        need_tick = true;
                    }
                }
            } else {
                // Lightweight 400ms display-mode check with zero HTTP or Match rebuild overhead.
                if display_mode != sink.last_display_mode() {
                    let update = Update {
                        game: sink.last_game(),
                        connection: Connection::Connected,
                        history: sink.last_history(),
                        display_mode,
                    };
                    if !sink.send(update) {
                        return;
                    }
                }
                let wait = session.time_until_fetch().min(cfg.display_mode_poll);
                if wait_or_wake(&wake_rx, commands, wait) {
                    need_tick = true;
                }
            }
        }

        *wake_slot.lock().unwrap() = None;
        thread::sleep(cfg.reconnect_delay);
    }
}

/// Waits up to `timeout` for a wake signal, coalescing burst worker wakeups cleanly.
fn wait_or_wake(
    wake_rx: &Receiver<()>,
    commands: &Mutex<VecDeque<SourceCmd>>,
    timeout: Duration,
) -> bool {
    if wake_rx.recv_timeout(timeout).is_ok() {
        if commands.lock().unwrap().is_empty() {
            thread::sleep(Duration::from_millis(60));
        }
        while wake_rx.try_recv().is_ok() {}
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvealer_core::Stats;
    use std::time::Instant;

    #[test]
    fn events_coalesce_bursts_to_latest_snapshot_and_close_cleanly() {
        let (tx, rx) = channel();
        let mut events = RiotEvents { rx };
        tx.send(Update {
            connection: Connection::ClientClosed,
            ..Default::default()
        })
        .unwrap();
        tx.send(Update {
            connection: Connection::Connected,
            ..Default::default()
        })
        .unwrap();
        let latest = events.next_update().unwrap();
        assert_eq!(latest.connection, Connection::Connected);
        drop(tx);
        assert_eq!(events.next_update(), None);
    }

    /// Live smoke test against a running Riot Client / VALORANT instance.
    /// Run with: `cargo test -p ruvealer-riot live_probe -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_probe() {
        let paths = AppPaths::from_env();
        let cfg = RiotConfig::default();
        let client = match RiotClient::connect(&paths, &cfg) {
            Ok(c) => Arc::new(c),
            Err(e) => {
                println!("RiotClient::connect() -> {e}");
                return;
            }
        };
        println!("Connected: region={} shard={}", client.region, client.shard);
        let (wake_tx, wake_rx) = channel();
        let mut session = LiveSession::new(client, paths, cfg, wake_tx);
        let start = Instant::now();
        match session.tick() {
            Ok((game, delay)) => {
                println!(
                    "Tick 0 ({:?}): phase={:?} mode={:?} map={:?} score={:?} players={} next_poll={:?}",
                    start.elapsed(),
                    game.phase,
                    game.mode,
                    game.map,
                    game.score,
                    game.players.len(),
                    delay
                );
                while start.elapsed() < Duration::from_secs(10) {
                    let _ = wake_rx.recv_timeout(Duration::from_secs(2));
                    if let Ok((g, _)) = session.tick() {
                        let loading = g
                            .players
                            .iter()
                            .filter(|p| p.stats == Stats::Loading)
                            .count();
                        let ready = g
                            .players
                            .iter()
                            .filter(|p| matches!(p.stats, Stats::Ready(_)))
                            .count();
                        let empty = g.players.iter().filter(|p| p.stats == Stats::Empty).count();
                        let unavail = g
                            .players
                            .iter()
                            .filter(|p| p.stats == Stats::Unavailable)
                            .count();
                        let ranked = g.players.iter().filter(|p| p.rank.is_some()).count();
                        println!(
                            "  t={:.1}s: ranked={ranked}/{} ready={ready} empty={empty} unavail={unavail} loading={loading}",
                            start.elapsed().as_secs_f32(),
                            g.players.len()
                        );
                        if loading == 0 {
                            break;
                        }
                    }
                }
            }
            Err(e) => println!("LiveSession::tick() -> {e}"),
        }
    }
}
