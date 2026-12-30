//! Live match data from the Riot Client's local API.
//!
//! The Riot Client writes a lockfile with a local port and password. That
//! grants access to the local API (presence, tokens, session info), and the
//! tokens it issues authorise the same remote VALORANT endpoints the game uses
//! for pre-game, core-game, names, ranks and match history.

mod careers;
mod catalog;
mod client;
mod session;

use client::{Error, Riot};
use ruvealer_core::{Connection, Match, MatchSource, Update};
use session::Session;
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};

const RECONNECT: Duration = Duration::from_secs(3);

pub struct RiotSource {
    rx: Receiver<Update>,
}

impl RiotSource {
    /// Starts the polling thread. It stops when this value is dropped.
    pub fn start() -> Self {
        let (tx, rx) = channel();
        thread::Builder::new()
            .name("riot-session".into())
            .spawn(move || run(&tx))
            .expect("failed to start the Riot session thread");
        Self { rx }
    }
}

impl MatchSource for RiotSource {
    fn poll(&mut self) -> Option<Update> {
        self.rx.try_iter().last()
    }
}

struct Sink<'a> {
    tx: &'a Sender<Update>,
    last: Option<Update>,
}

impl Sink<'_> {
    /// Returns false once the receiver is gone.
    fn send(&mut self, update: Update) -> bool {
        if self.last.as_ref() == Some(&update) {
            return true;
        }
        self.last = Some(update.clone());
        self.tx.send(update).is_ok()
    }

    fn last_game(&self) -> Match {
        self.last.as_ref().map(|u| u.game.clone()).unwrap_or_default()
    }
}

fn closed(e: &Error) -> Connection {
    match e {
        Error::ClientClosed => Connection::ClientClosed,
        Error::GameClosed => Connection::GameClosed,
        e => Connection::Error(e.to_string()),
    }
}

fn run(tx: &Sender<Update>) {
    let mut sink = Sink { tx, last: None };
    loop {
        let riot = match Riot::connect() {
            Ok(riot) => Arc::new(riot),
            Err(e) => {
                let update = Update {
                    game: Match::default(),
                    connection: closed(&e),
                };
                if !sink.send(update) {
                    return;
                }
                thread::sleep(RECONNECT);
                continue;
            }
        };
        let (wake_tx, wake) = channel();
        let mut session = Session::new(riot, wake_tx);
        let mut failures = 0u32;
        loop {
            match session.tick() {
                Ok((game, delay)) => {
                    failures = 0;
                    let update = Update {
                        game,
                        connection: Connection::Connected,
                    };
                    if !sink.send(update) {
                        return;
                    }
                    // Career workers wake the loop early so results appear promptly.
                    if wake.recv_timeout(delay).is_ok() {
                        thread::sleep(Duration::from_millis(150));
                        while wake.try_recv().is_ok() {}
                    }
                }
                Err(e @ (Error::ClientClosed | Error::GameClosed)) => {
                    sink.send(Update {
                        game: Match::default(),
                        connection: closed(&e),
                    });
                    break;
                }
                Err(e) => {
                    failures += 1;
                    // Keep the last roster through brief outages.
                    if failures >= 3 {
                        let update = Update {
                            game: sink.last_game(),
                            connection: closed(&e),
                        };
                        if !sink.send(update) {
                            return;
                        }
                    }
                    if failures >= 20 {
                        break;
                    }
                    let wait = match e {
                        Error::RateLimited(wait) => wait.min(Duration::from_secs(30)),
                        _ => RECONNECT,
                    };
                    thread::sleep(wait);
                }
            }
        }
        thread::sleep(RECONNECT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live smoke test against a running Riot Client / VALORANT instance.
    /// Run with: `cargo test -p ruvealer-riot live_probe -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_probe() {
        let riot = match Riot::connect() {
            Ok(r) => Arc::new(r),
            Err(e) => {
                println!("Riot::connect() -> {e}");
                return;
            }
        };
        println!("Connected: region={} shard={}", riot.region, riot.shard);
        let (wake_tx, _wake_rx) = channel();
        let mut session = Session::new(riot, wake_tx);
        match session.tick() {
            Ok((game, delay)) => {
                println!(
                    "Tick ok: phase={:?} mode={:?} map={:?} score={:?} players={} next_poll={:?}",
                    game.phase,
                    game.mode,
                    game.map,
                    game.score,
                    game.players.len(),
                    delay
                );
            }
            Err(e) => println!("Session::tick() -> {e}"),
        }
    }
}
