//! Riot Client local & remote API adapter implementing `MatchEvents` & `MatchCommands`.
//!
//! Reads the Riot Client lockfile to authenticate against local (`127.0.0.1`)
//! and authorized VALORANT shard endpoints (`glz`, `pd`, `shared`).

mod cache;
mod config;
mod diagnostics;
mod dto;
mod error;
mod repositories;
mod runtime;
mod services;
mod storage;
mod transport;

use config::{AppPaths, RiotConfig};
use error::RiotError;
use rucon_core::{
    Connection, DisplayMode, HistoryState, Match, MatchCommands, MatchEvents, Update,
};
use runtime::Mailbox;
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wake {
    Live,
    Roster,
    History,
    Control,
}

#[derive(PartialEq, Eq)]
enum SourceCmd {
    RefreshHistory,
    HydrateMatchRanks(String),
}

/// Coalescing event stream fed by the background Riot session supervisor.
pub struct RiotEvents {
    rx: Arc<Mailbox>,
    wake_slot: Arc<Mutex<Option<Sender<Wake>>>>,
}

impl MatchEvents for RiotEvents {
    fn next_update(&mut self) -> Option<Update> {
        self.rx.next()
    }

    fn poll_update(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Update>> {
        self.rx.poll_next(cx)
    }
}

impl Drop for RiotEvents {
    fn drop(&mut self) {
        self.rx.close();
        if let Some(wake) = self
            .wake_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            let _ = wake.send(Wake::Control);
        }
    }
}

/// Non-blocking command handle waking the background Riot supervisor immediately.
pub struct RiotCommands {
    commands: Arc<Mutex<VecDeque<SourceCmd>>>,
    wake_tx: Arc<Mutex<Option<Sender<Wake>>>>,
}

impl RiotCommands {
    fn enqueue(&self, cmd: SourceCmd) {
        let mut queue = self.commands.lock().unwrap();
        if queue.contains(&cmd) {
            return;
        }
        queue.push_back(cmd);
        drop(queue);
        if let Some(wake) = self.wake_tx.lock().unwrap().as_ref() {
            let _ = wake.send(Wake::Control);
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

/// Owned by main, outside GPUI's UI thread callbacks. Stop the session when the
/// event loop exits even if a background receiver is still blocked.
pub struct SessionGuard {
    mailbox: Arc<Mailbox>,
    wake_slot: Arc<Mutex<Option<Sender<Wake>>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.mailbox.close();
        if let Some(wake) = self
            .wake_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            let _ = wake.send(Wake::Control);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl RiotSource {
    pub fn start() -> (RiotEvents, RiotCommands, SessionGuard) {
        Self::start_with(AppPaths::from_env(), RiotConfig::default())
    }

    fn start_with(paths: AppPaths, cfg: RiotConfig) -> (RiotEvents, RiotCommands, SessionGuard) {
        let rx = Arc::new(Mailbox::default());
        let tx = rx.clone();
        let commands = Arc::new(Mutex::new(VecDeque::new()));
        let wake_tx = Arc::new(Mutex::new(None));
        let (cmd_queue, wake_slot) = (commands.clone(), wake_tx.clone());
        let worker = thread::Builder::new()
            .name("riot-session".into())
            .spawn(move || {
                supervise(&tx, &cmd_queue, &wake_slot, &paths, cfg);
                tx.close();
            })
            .expect("failed to start Riot session thread");

        (
            RiotEvents {
                rx: rx.clone(),
                wake_slot: wake_tx.clone(),
            },
            RiotCommands {
                commands,
                wake_tx: wake_tx.clone(),
            },
            SessionGuard {
                mailbox: rx,
                wake_slot: wake_tx,
                worker: Some(worker),
            },
        )
    }
}

struct SnapshotSink<'a> {
    tx: &'a Mailbox,
    last: Option<Update>,
}

impl SnapshotSink<'_> {
    /// Publishes an update only when it differs from the previous snapshot.
    /// Returns `false` once the receiver has been dropped.
    fn send(&mut self, update: Update) -> bool {
        if self.tx.closed() {
            return false;
        }
        if self.last.as_ref() == Some(&update) {
            return true;
        }
        self.last = Some(update.clone());
        self.tx.send(update)
    }

    fn last_game(&self) -> Arc<Match> {
        self.last
            .as_ref()
            .map(|u| u.game.clone())
            .unwrap_or_default()
    }

    fn last_history(&self) -> Arc<HistoryState> {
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
    tx: &Mailbox,
    commands: &Mutex<VecDeque<SourceCmd>>,
    wake_slot: &Mutex<Option<Sender<Wake>>>,
    paths: &AppPaths,
    cfg: RiotConfig,
) {
    let mut sink = SnapshotSink { tx, last: None };
    let mut offline_display = DisplayModeWatcher::new(&paths.valorant_config, None);
    while !tx.closed() {
        let client: Arc<dyn transport::RiotApi> = match RiotClient::connect(paths, &cfg) {
            Ok(client) => Arc::new(client),
            Err(err) => {
                diagnostics::record("connection_unavailable");
                let update = Update {
                    game: Arc::default(),
                    connection: err.to_connection(),
                    history: Arc::default(),
                    display_mode: offline_display.poll(),
                };
                if !sink.send(update) {
                    return;
                }
                tx.wait(cfg.reconnect_delay);
                continue;
            }
        };

        let (wake_tx, wake_rx) = channel();
        *wake_slot.lock().unwrap() = Some(wake_tx.clone());
        let mut session = LiveSession::new(client, paths.clone(), cfg, wake_tx);
        let mut consecutive_failures = 0u32;
        let mut need_tick = true;
        let mut seeded = false;

        let drain_commands = |session: &LiveSession| {
            while let Some(cmd) = commands.lock().unwrap().pop_front() {
                match cmd {
                    SourceCmd::RefreshHistory => session.request_history(),
                    SourceCmd::HydrateMatchRanks(id) => session.request_match_ranks(id),
                }
            }
        };

        loop {
            if tx.closed() {
                return;
            }
            // Wait until the first tick has read local presence and seeded
            // `X-Riot-ClientVersion` before dispatching remote history commands.
            if seeded {
                drain_commands(&session);
            }

            let display_mode = session.display_mode();
            let game = if need_tick || session.fetch_due() {
                let changed = std::mem::take(&mut need_tick);
                match session.tick(changed) {
                    Ok(game) => {
                        consecutive_failures = 0;
                        if !seeded {
                            seeded = true;
                            drain_commands(&session);
                        }
                        game
                    }
                    Err(err @ (RiotError::ClientClosed | RiotError::GameClosed)) => {
                        sink.send(Update {
                            game: Arc::default(),
                            connection: err.to_connection(),
                            history: Arc::default(),
                            display_mode,
                        });
                        break;
                    }
                    Err(err) => {
                        consecutive_failures += 1;
                        diagnostics::record("session_retry");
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
                            RiotError::RateLimited(wait) => wait.min(cfg.session_retry_limit),
                            _ => cfg.reconnect_delay,
                        };
                        tx.wait(wait);
                        need_tick = true;
                        continue;
                    }
                }
            } else {
                None
            };

            let history = session.history_state();
            if game.is_some()
                || display_mode != sink.last_display_mode()
                || sink.last.as_ref().is_none_or(|s| {
                    !Arc::ptr_eq(&s.history, &history) || s.connection != Connection::Connected
                })
            {
                let update = Update {
                    game: game.map(Arc::new).unwrap_or_else(|| sink.last_game()),
                    connection: Connection::Connected,
                    history,
                    display_mode,
                };
                if !sink.send(update) {
                    return;
                }
            }
            let wait = session
                .time_until_fetch()
                .min(session.display_mode_poll_interval());
            need_tick = wait_or_wake(&wake_rx, wait, cfg.wake_delay);
        }
        *wake_slot.lock().unwrap() = None;
        drop(session);
        offline_display = DisplayModeWatcher::new(&paths.valorant_config, None);
        tx.wait(cfg.reconnect_delay);
    }
}

/// Batch worker completions for at most a frame. Live transitions and clicks
/// interrupt that wait. History and settings changes don't require a new roster.
fn wait_or_wake(rx: &Receiver<Wake>, timeout: Duration, coalesce: Duration) -> bool {
    let Ok(mut event) = rx.recv_timeout(timeout) else {
        return false;
    };
    let deadline = std::time::Instant::now() + coalesce.min(timeout);
    let mut roster = false;
    loop {
        roster |= event == Wake::Roster;
        if matches!(event, Wake::Live | Wake::Control) || std::time::Instant::now() >= deadline {
            break;
        }
        let Ok(next) =
            rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        else {
            break;
        };
        event = next;
    }
    for event in rx.try_iter() {
        roster |= event == Wake::Roster;
    }
    roster
}

#[cfg(test)]
mod tests {
    use super::*;
    use rucon_core::Stats;
    use std::time::Instant;

    #[test]
    fn roster_wakes_are_preserved_and_history_does_not_rebuild_the_game() {
        let (tx, rx) = channel();
        tx.send(Wake::History).unwrap();
        assert!(!wait_or_wake(&rx, Duration::ZERO, Duration::ZERO));
        tx.send(Wake::Roster).unwrap();
        tx.send(Wake::Control).unwrap();
        assert!(wait_or_wake(&rx, Duration::ZERO, Duration::ZERO));
        tx.send(Wake::History).unwrap();
        tx.send(Wake::Live).unwrap();
        let start = Instant::now();
        assert!(!wait_or_wake(
            &rx,
            Duration::from_secs(3),
            Duration::from_secs(3)
        ));
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn events_coalesce_bursts_to_latest_snapshot_and_close_cleanly() {
        let tx = Arc::new(Mailbox::default());
        let mut events = RiotEvents {
            rx: tx.clone(),
            wake_slot: Arc::new(Mutex::new(None)),
        };
        assert!(tx.send(Update {
            connection: Connection::ClientClosed,
            ..Default::default()
        }));
        assert!(tx.send(Update {
            connection: Connection::Connected,
            ..Default::default()
        }));
        let latest = events.next_update().unwrap();
        assert_eq!(latest.connection, Connection::Connected);
        tx.close();
        assert_eq!(events.next_update(), None);
    }

    #[test]
    fn shutdown_interrupts_reconnect_even_if_the_ui_is_still_listening() {
        let missing =
            std::env::temp_dir().join(format!("rucon-missing-client-{}", std::process::id()));
        let cfg = RiotConfig {
            reconnect_delay: Duration::from_secs(10),
            ..RiotConfig::default()
        };
        let (mut events, _commands, guard) = RiotSource::start_with(AppPaths::under(&missing), cfg);
        assert_eq!(
            events.next_update().unwrap().connection,
            Connection::ClientClosed
        );
        let start = Instant::now();
        drop(guard);
        assert!(start.elapsed() < Duration::from_secs(3));
        assert!(events.next_update().is_none());
    }

    /// Live smoke test against a running Riot Client / VALORANT instance.
    /// Run with: `cargo test -p rucon-riot live_probe -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_probe() {
        let paths = AppPaths::from_env();
        let cfg = RiotConfig::default();
        match RiotClient::connect(&paths, &cfg) {
            Ok(c) => {
                println!("Connected: region={} shard={}", c.region, c.shard);
                let client: Arc<dyn transport::RiotApi> = Arc::new(c);
                run_live_probe(client, paths, cfg);
            }
            Err(e) => println!("RiotClient::connect() -> {e}"),
        }
    }

    fn run_live_probe(client: Arc<dyn transport::RiotApi>, paths: AppPaths, cfg: RiotConfig) {
        let (wake_tx, wake_rx) = channel();
        let mut session = LiveSession::new(client, paths, cfg, wake_tx);
        let start = Instant::now();
        match session.tick(true) {
            Ok(None) => panic!("First snapshot missing"),
            Ok(Some(game)) => {
                let delay = session.time_until_fetch();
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
                    if let Ok(Some(g)) = session.tick(true) {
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
