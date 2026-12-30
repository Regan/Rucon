//! The window only needs the newest complete snapshot during a worker burst.
use rucon_core::Update;
use std::sync::{Condvar, Mutex};

#[derive(Default)]
struct State {
    newest: Option<Update>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Mailbox {
    state: Mutex<State>,
    ready: Condvar,
}

impl Mailbox {
    pub(super) fn send(&self, update: Update) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return false;
        }
        state.newest = Some(update);
        self.ready.notify_one();
        true
    }
    pub(super) fn next(&self) -> Option<Update> {
        let mut state = self
            .ready
            .wait_while(self.state.lock().unwrap(), |s| {
                !s.closed && s.newest.is_none()
            })
            .unwrap();
        state.newest.take()
    }
    pub(super) fn closed(&self) -> bool {
        self.state.lock().unwrap().closed
    }
    pub(super) fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.ready.notify_all();
    }
    pub(super) fn wait(&self, delay: std::time::Duration) {
        let _wait = self
            .ready
            .wait_timeout_while(self.state.lock().unwrap(), delay, |s| !s.closed)
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shutdown_releases_idle_reader_and_prevents_further_publication() {
        let mailbox = Mailbox::default();
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| mailbox.next());
            mailbox.close();
            assert_eq!(waiter.join().unwrap(), None);
        });
        assert!(!mailbox.send(Update::default()));
    }
}
