//! 3-stage blocking priority work queue for career & MMR background workers.
//!
//! Priority order:
//! 1. Ranks & RR (`/mmr/v1/players`)
//! 2. Recent match ID lists (`/match-history/v1/history`)
//! 3. Round-robin match details (`/match-details/v1/matches`), one pass per player.

use ruvealer_core::{HISTORY_LIMIT, Mode};
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
};

pub(super) struct DetailJob {
    pub(super) puuid: String,
    pub(super) mode: Mode,
    pub(super) match_id: String,
    pub(super) detail_id: String,
    pub(super) pass: usize,
    pub(super) is_last: bool,
}

pub(super) enum Job {
    Rank(String, String),
    History(String, Mode, String),
    Detail(DetailJob),
}

struct PriorityQueue {
    ranks: VecDeque<(String, String)>,
    history: VecDeque<(String, Mode, String)>,
    details: [VecDeque<DetailJob>; HISTORY_LIMIT],
    closed: bool,
}

impl Default for PriorityQueue {
    fn default() -> Self {
        Self {
            ranks: VecDeque::new(),
            history: VecDeque::new(),
            details: std::array::from_fn(|_| VecDeque::new()),
            closed: false,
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

    pub(super) fn push_history(&self, puuid: String, mode: Mode, match_id: String) {
        self.state
            .lock()
            .unwrap()
            .history
            .push_back((puuid, mode, match_id));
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
            if let Some((puuid, match_id)) = q.ranks.pop_front() {
                return Some(Job::Rank(puuid, match_id));
            }
            if let Some((puuid, mode, match_id)) = q.history.pop_front() {
                return Some(Job::History(puuid, mode, match_id));
            }
            for bucket in &mut q.details {
                if let Some(job) = bucket.pop_front() {
                    return Some(Job::Detail(job));
                }
            }
            if q.closed {
                return None;
            }
            q = self.ready.wait(q).unwrap();
        }
    }

    pub(super) fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.ready.notify_all();
    }
}
