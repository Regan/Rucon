//! Local Riot Client WAMP WebSocket push listener (`wss://127.0.0.1:<port>/`).
//!
//! Subscribes to `OnJsonApiEvent_chat_v4_presences` and external-session events
//! so Agent Select, match loading, round score changes, and game exit wake
//! `LiveSession` in <50ms instead of waiting for periodic HTTP polls.

use crate::config::RiotConfig;
use native_tls::TlsConnector;
use serde_json::Value;
use std::{
    io::ErrorKind,
    net::TcpStream,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Sender,
    },
    thread,
    time::Duration,
};
use tungstenite::{
    ClientRequestBuilder, Connector, Error as WsError, Message, client_tls_with_config,
};

const PRESENCE_EVENT: &str = "OnJsonApiEvent_chat_v4_presences";
const SESSION_EVENT: &str = "OnJsonApiEvent_product-session_v1_external-sessions";

/// Background WebSocket listener pushing instant presence/session invalidations.
/// Dropping the watcher stops the listener thread cleanly.
pub(crate) struct LocalWsWatcher {
    worker: Option<thread::JoinHandle<()>>,
    state: Arc<WatchState>,
}

#[derive(Default)]
struct WatchState {
    stop: AtomicBool,
    connected: AtomicBool,
    dirty: AtomicBool,
    epoch: AtomicU64,
    tracked: RwLock<Vec<String>>,
}

impl Drop for LocalWsWatcher {
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl LocalWsWatcher {
    pub(crate) fn cancel(&self) {
        self.state.stop.store(true, Ordering::Release);
    }
    pub(crate) fn track(&self, roster: &[&str]) {
        let mut ids = self.state.tracked.write().unwrap();
        ids.truncate(1);
        ids.extend(roster.iter().map(|id| (*id).to_owned()));
    }

    pub(crate) fn start(
        local_id: String,
        port: u16,
        basic_auth: String,
        wake: Sender<crate::Wake>,
        cfg: RiotConfig,
    ) -> Self {
        let state = Arc::new(WatchState {
            tracked: RwLock::new(vec![local_id]),
            ..Default::default()
        });
        let watcher = state.clone();
        let worker = thread::Builder::new()
            .name("riot-local-ws".into())
            .spawn(move || run_loop(port, &basic_auth, &watcher, &wake, cfg))
            .ok();
        Self { worker, state }
    }

    /// True while the local WebSocket subscription is live.
    pub(crate) fn is_connected(&self) -> bool {
        self.state.connected.load(Ordering::Acquire)
    }

    /// Monotonic counter incremented on every successful WebSocket connection.
    pub(crate) fn epoch(&self) -> u64 {
        self.state.epoch.load(Ordering::Acquire)
    }

    /// True when a push event is pending without clearing the flag.
    pub(crate) fn is_dirty(&self) -> bool {
        self.state.dirty.load(Ordering::Acquire)
    }

    /// Atomically checks and clears whether a push event arrived since the last tick.
    pub(crate) fn take_dirty(&self) -> bool {
        self.state.dirty.swap(false, Ordering::AcqRel)
    }
}

fn run_loop(
    port: u16,
    basic_auth: &str,
    state: &WatchState,
    wake: &Sender<crate::Wake>,
    cfg: RiotConfig,
) {
    let WatchState {
        stop,
        connected,
        dirty,
        epoch,
        tracked,
    } = state;
    let mut reported_connect_failure = false;
    while !stop.load(Ordering::Acquire) {
        if let Some(mut socket) = connect(port, basic_auth, cfg.ws_timeout) {
            reported_connect_failure = false;
            epoch.fetch_add(1, Ordering::AcqRel);
            connected.store(true, Ordering::Release);
            loop {
                if stop.load(Ordering::Acquire) {
                    let _ = socket.close(None);
                    break;
                }
                match socket.read() {
                    Ok(Message::Text(text)) => {
                        if !dirty.load(Ordering::Acquire)
                            && is_relevant_wamp_event(text.as_str(), &tracked.read().unwrap())
                            && !dirty.swap(true, Ordering::AcqRel)
                            && wake.send(crate::Wake::Live).is_err()
                        {
                            return;
                        }
                    }
                    Ok(Message::Ping(payload)) => {
                        let _ = socket.send(Message::Pong(payload));
                    }
                    Ok(Message::Close(_)) => {
                        if !stop.load(Ordering::Acquire) {
                            crate::diagnostics::record("ws_disconnected");
                        }
                        break;
                    }
                    Ok(_) => {}
                    Err(WsError::Io(ref err))
                        if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                    {
                        continue;
                    }
                    Err(_) => {
                        if !stop.load(Ordering::Acquire) {
                            crate::diagnostics::record("ws_disconnected");
                        }
                        break;
                    }
                }
            }
            connected.store(false, Ordering::Release);
        } else if !reported_connect_failure {
            reported_connect_failure = true;
            crate::diagnostics::record("ws_connect_failed");
        }

        // Wait gently before retrying so a closed Riot Client doesn't busy-spin.
        for _ in 0..6 {
            if stop.load(Ordering::Acquire) {
                return;
            }
            thread::sleep(cfg.reconnect_delay / 6);
        }
    }
}

fn connect(
    port: u16,
    basic_auth: &str,
    timeout: Duration,
) -> Option<tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>> {
    let stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;

    // Only the localhost Riot Client server uses a self-signed certificate.
    let tls = TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .ok()?;
    let uri = format!("wss://127.0.0.1:{port}/").parse().ok()?;
    let req = ClientRequestBuilder::new(uri).with_header("Authorization", basic_auth);
    let (mut socket, _) =
        client_tls_with_config(req, stream, None, Some(Connector::NativeTls(tls))).ok()?;

    socket
        .send(Message::Text(format!(r#"[5,"{PRESENCE_EVENT}"]"#).into()))
        .ok()?;
    socket
        .send(Message::Text(format!(r#"[5,"{SESSION_EVENT}"]"#).into()))
        .ok()?;
    Some(socket)
}

/// Checks whether a WAMP message is a relevant Riot presence or session event.
fn is_relevant_wamp_event(raw: &str, tracked: &[String]) -> bool {
    if !raw.starts_with("[8,") || (!raw.contains(PRESENCE_EVENT) && !raw.contains(SESSION_EVENT)) {
        return false;
    }
    let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    if parts.first().and_then(Value::as_u64) != Some(8) {
        return false;
    }
    let Some(topic) = parts.get(1).and_then(Value::as_str) else {
        return false;
    };
    if topic == SESSION_EVENT {
        return true;
    }
    if topic != PRESENCE_EVENT {
        return false;
    }
    // Filter out non-VALORANT chat presence noise (e.g. League/Riot Client status).
    let Some(presences) = parts
        .get(2)
        .and_then(|d| d.pointer("/data/presences"))
        .and_then(Value::as_array)
    else {
        return true;
    };
    presences.iter().any(|p| {
        p.get("product")
            .and_then(Value::as_str)
            .is_none_or(|product| product == "valorant")
            && p.get("puuid")
                .and_then(Value::as_str)
                .is_none_or(|id| id.is_empty() || tracked.iter().any(|t| t == id))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_relevant_valorant_wamp_events() {
        let ids = ["me".to_owned(), "ally".to_owned()];
        let val_presence = r#"[8,"OnJsonApiEvent_chat_v4_presences",{"data":{"presences":[{"product":"valorant","puuid":"me"}]}}]"#;
        assert!(is_relevant_wamp_event(val_presence, &ids));
        assert!(!is_relevant_wamp_event(
            &val_presence.replace("me", "other"),
            &ids
        ));
        assert!(is_relevant_wamp_event(
            &val_presence.replace("me", "ally"),
            &ids
        ));

        let lol_presence = r#"[8,"OnJsonApiEvent_chat_v4_presences",{"data":{"presences":[{"product":"league_of_legends","puuid":"me"}]}}]"#;
        assert!(!is_relevant_wamp_event(lol_presence, &ids));

        let session = r#"[8,"OnJsonApiEvent_product-session_v1_external-sessions",{"data":{}}]"#;
        assert!(is_relevant_wamp_event(session, &ids));

        assert!(!is_relevant_wamp_event("", &ids));
        assert!(!is_relevant_wamp_event(
            r#"[5,"OnJsonApiEvent_chat_v4_presences"]"#,
            &ids
        ));
    }
}
