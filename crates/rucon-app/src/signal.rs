//! Single-consumer async event queue bridging OS callbacks (global hotkeys,
//! system tray events, single-instance wakeups) onto GPUI's foreground executor
//! without pinning a blocking worker thread.

use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{Mutex, PoisonError},
    task::{Context, Poll, Waker},
};

struct Inner<T> {
    queue: VecDeque<T>,
    waker: Option<Waker>,
}

pub(crate) struct EventQueue<T>(Mutex<Inner<T>>);

impl<T> EventQueue<T> {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(Inner {
            queue: VecDeque::new(),
            waker: None,
        }))
    }

    pub(crate) fn push(&self, item: T) {
        let waker = {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            state.queue.push_back(item);
            state.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub(crate) const fn next(&self) -> Next<'_, T> {
        Next(self)
    }
}

pub(crate) struct Next<'a, T>(&'a EventQueue<T>);

impl<T> Future for Next<'_, T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(item) = state.queue.pop_front() {
            Poll::Ready(item)
        } else {
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::task::Wake;

    struct TestWake(AtomicBool);
    impl Wake for TestWake {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn event_queue_preserves_fifo_order_and_wakes_pending_future() {
        let queue = EventQueue::new();
        let flag = Arc::new(TestWake(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        let mut cx = Context::from_waker(&waker);

        let mut fut = queue.next();
        assert_eq!(Pin::new(&mut fut).poll(&mut cx), Poll::Pending);
        assert!(!flag.0.load(Ordering::SeqCst));

        queue.push(10u32);
        queue.push(20u32);
        assert!(flag.0.load(Ordering::SeqCst));
        assert_eq!(Pin::new(&mut fut).poll(&mut cx), Poll::Ready(10));

        let mut second = queue.next();
        assert_eq!(Pin::new(&mut second).poll(&mut cx), Poll::Ready(20));
    }
}
