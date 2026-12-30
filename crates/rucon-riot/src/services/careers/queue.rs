//! 3-stage blocking priority work queue for career & MMR background workers.
//!
//! Priority order:
//! 1. Ranks & RR (`/mmr/v1/players`)
//! 2. Recent match ID lists (`/match-history/v1/history`)
//! 3. Round-robin match details (`/match-details/v1/matches`), one pass per player.

use super::Request;
use rucon_core::HISTORY_LIMIT;
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
};

pub(super) struct DetailJob {
    pub(super) request: Request,
    pub(super) detail_id: String,
    pub(super) pass: usize,
}

pub(super) enum Job {
    Rank(String, String),
    History(Request),
    Detail(DetailJob),
}

struct PriorityQueue {
    ranks: VecDeque<(String, String)>,
    history: VecDeque<Request>,
    details: [VecDeque<DetailJob>; HISTORY_LIMIT],
    closed: bool,
    detail_busy: bool,
}

impl Default for PriorityQueue {
    fn default() -> Self {
        Self {
            ranks: VecDeque::new(),
            history: VecDeque::new(),
            details: std::array::from_fn(|_| VecDeque::new()),
            closed: false,
            detail_busy: false,
        }
    }
}

pub(super) struct SharedQueue {
    state: Mutex<PriorityQueue>,
    ready: Condvar,
}

impl Default for SharedQueue {
    fn default() -> Self {
        Self {
            state: Mutex::new(PriorityQueue::default()),
            ready: Condvar::new(),
        }
    }
}

impl SharedQueue {
    pub(super) fn push_rank(&self, puuid: String, match_id: String) {
        self.state
            .lock()
            .unwrap()
            .ranks
            .push_back((puuid, match_id));
        self.ready.notify_one();
    }

    pub(super) fn push_history(&self, request: Request) {
        self.state.lock().unwrap().history.push_back(request);
        self.ready.notify_one();
    }

    pub(super) fn push_detail(&self, job: DetailJob) {
        let pass = job.pass.min(HISTORY_LIMIT - 1);
        self.state.lock().unwrap().details[pass].push_back(job);
        self.ready.notify_one();
    }

    pub(super) fn pop(&self) -> Option<Job> {
        let mut q = self.state.lock().unwrap();
        loop {
            if q.closed {
                return None;
            }
            if let Some((puuid, match_id)) = q.ranks.pop_front() {
                return Some(Job::Rank(puuid, match_id));
            }
            if let Some(request) = q.history.pop_front() {
                return Some(Job::History(request));
            }
            // Keep other workers available for new ranks while the detail
            // worker waits on network pacing or persists a snapshot.
            if !q.detail_busy
                && let Some(job) = q.details.iter_mut().find_map(VecDeque::pop_front)
            {
                q.detail_busy = true;
                return Some(Job::Detail(job));
            }
            q = self.ready.wait(q).unwrap();
        }
    }

    pub(super) fn finish_detail(&self) {
        self.state.lock().unwrap().detail_busy = false;
        self.ready.notify_one();
    }

    pub(super) fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.ready.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranks_precede_history_and_newer_detail_passes() {
        use super::super::{CareerKey, PlayerId};
        let queue = SharedQueue::default();
        let request = Request {
            key: CareerKey {
                player: PlayerId("player".into()),
                mode: rucon_core::Mode::Competitive,
            },
            generation: 0,
        };
        for pass in [1, 0] {
            queue.push_detail(DetailJob {
                request: request.clone(),
                detail_id: format!("d{pass}"),
                pass,
            });
        }
        queue.push_history(request);
        queue.push_rank("p".into(), "m".into());
        assert!(matches!(queue.pop(), Some(Job::Rank(..))));
        assert!(matches!(queue.pop(), Some(Job::History(_))));
        assert!(matches!(
            queue.pop(),
            Some(Job::Detail(DetailJob { pass: 0, .. }))
        ));
        queue.push_rank("other".into(), "m".into());
        assert!(matches!(queue.pop(), Some(Job::Rank(..))));
        queue.finish_detail();
        assert!(matches!(
            queue.pop(),
            Some(Job::Detail(DetailJob { pass: 1, .. }))
        ));
    }

    #[test]
    fn close_cancels_pending_requests() {
        let queue = SharedQueue::default();
        queue.push_rank("player".into(), "match".into());
        queue.close();
        assert!(queue.pop().is_none());
    }
}
