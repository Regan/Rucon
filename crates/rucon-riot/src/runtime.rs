//! The window only needs the newest complete snapshot during a worker burst.
use rucon_core::Update;
use std::{
    sync::{Condvar, Mutex},
    task::{Context, Poll, Waker},
};

#[derive(Default)]
struct State {
    newest: Option<Update>,
    closed: bool,
    waker: Option<Waker>,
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
        let waker = state.waker.take();
        drop(state);
        if let Some(waker) = waker {
            waker.wake();
        } else {
            self.ready.notify_one();
        }
        true
    }
    pub(super) fn poll_next(&self, cx: &mut Context<'_>) -> Poll<Option<Update>> {
        let mut state = self.state.lock().unwrap();
        if state.closed || state.newest.is_some() {
            return Poll::Ready(state.newest.take());
        }
        match &mut state.waker {
            Some(waker) => waker.clone_from(cx.waker()),
            None => state.waker = Some(cx.waker().clone()),
        }
        Poll::Pending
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
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.closed = true;
        let waker = state.waker.take();
        drop(state);
        if let Some(waker) = waker {
            waker.wake();
        }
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

    #[test]
    fn async_reader_wakes_once_per_burst_and_on_shutdown() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        struct Counter(AtomicUsize);
        impl std::task::Wake for Counter {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let counter = Arc::new(Counter(AtomicUsize::new(0)));
        let waker = Waker::from(counter.clone());
        let mut cx = Context::from_waker(&waker);
        let mailbox = Mailbox::default();
        assert!(mailbox.poll_next(&mut cx).is_pending());
        mailbox.send(Update::default());
        let newest = Update {
            connection: rucon_core::Connection::Connected,
            ..Default::default()
        };
        mailbox.send(newest.clone());
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
        assert_eq!(mailbox.poll_next(&mut cx), Poll::Ready(Some(newest)));
        assert!(mailbox.poll_next(&mut cx).is_pending());
        mailbox.close();
        assert_eq!(counter.0.load(Ordering::SeqCst), 2);
        assert_eq!(mailbox.poll_next(&mut cx), Poll::Ready(None));
    }
}
