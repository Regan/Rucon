//! Blocking priority work queue shared by live lookups and career workers.
//!
//! Priority order:
//! 1. Visible names and party metadata, then ranks & RR (`/mmr/v1/players`)
//! 2. Recent match ID lists (`/match-history/v1/history`)
//! 3. Round-robin match details (`/match-details/v1/matches`), one pass per player.
//! 4. Startup refresh and on-demand scoreboard ranks.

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

type Lookup = Box<dyn FnOnce() + Send>;

pub(super) enum Job {
    Background(Lookup),
    Lookup(Lookup),
    Seasons,
    Rank(String, String),
    History(Request),
    Detail(DetailJob),
}

struct PriorityQueue {
    background: VecDeque<Lookup>,
    background_busy: usize,
    lookups: VecDeque<Lookup>,
    seasons_queued: bool,
    seasons_busy: bool,
    ranks: VecDeque<(String, String)>,
    history: VecDeque<Request>,
    details: [VecDeque<DetailJob>; HISTORY_LIMIT],
    closed: bool,
    detail_busy: bool,
}

impl Default for PriorityQueue {
    fn default() -> Self {
        Self {
            background: VecDeque::new(),
            background_busy: 0,
            lookups: VecDeque::new(),
            seasons_queued: false,
            seasons_busy: false,
            ranks: VecDeque::new(),
            history: VecDeque::new(),
            details: std::array::from_fn(|_| VecDeque::new()),
            closed: false,
            detail_busy: false,
        }
    }
}

pub(super) struct SharedQueue {
    background_limit: usize,
    state: Mutex<PriorityQueue>,
    ready: Condvar,
}

impl SharedQueue {
    pub(super) fn new(workers: usize) -> Self {
        Self {
            // Leave one worker available for live jobs, including ranks a history lookup may be waiting on.
            background_limit: workers.saturating_sub(1).max(1),
            state: Mutex::new(PriorityQueue::default()),
            ready: Condvar::new(),
        }
    }

    pub(super) fn push_background(&self, task: Lookup) {
        let mut q = self.state.lock().unwrap();
        if !q.closed {
            q.background.push_back(task);
            self.ready.notify_one();
        }
    }

    pub(super) fn finish_background(&self) {
        self.state.lock().unwrap().background_busy -= 1;
        self.ready.notify_one();
    }

    pub(super) fn push_lookup(&self, task: Lookup) {
        let mut q = self.state.lock().unwrap();
        if !q.closed {
            q.lookups.push_back(task);
            self.ready.notify_one();
        }
    }

    pub(super) fn require_seasons(&self) {
        let mut q = self.state.lock().unwrap();
        if !q.closed && !q.seasons_busy {
            q.seasons_queued = true;
            self.ready.notify_one();
        }
    }

    pub(super) fn finish_seasons(&self) {
        self.state.lock().unwrap().seasons_busy = false;
        self.ready.notify_all();
    }

    pub(super) fn push_rank(&self, puuid: String, match_id: String) {
        let mut q = self.state.lock().unwrap();
        if !q.closed {
            q.ranks.push_back((puuid, match_id));
            self.ready.notify_one();
        }
    }

    pub(super) fn push_history(&self, request: Request) {
        let mut q = self.state.lock().unwrap();
        if !q.closed {
            q.history.push_back(request);
            self.ready.notify_one();
        }
    }

    pub(super) fn push_detail(&self, job: DetailJob) {
        let pass = job.pass.min(HISTORY_LIMIT - 1);
        let mut q = self.state.lock().unwrap();
        if !q.closed {
            q.details[pass].push_back(job);
            self.ready.notify_one();
        }
    }

    pub(super) fn pop(&self) -> Option<Job> {
        let mut q = self.state.lock().unwrap();
        loop {
            if q.closed {
                return None;
            }
            if let Some(task) = q.lookups.pop_front() {
                return Some(Job::Lookup(task));
            }
            if std::mem::take(&mut q.seasons_queued) {
                q.seasons_busy = true;
                return Some(Job::Seasons);
            }
            if !q.seasons_busy
                && let Some((puuid, match_id)) = q.ranks.pop_front()
            {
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
            if q.background_busy < self.background_limit
                && let Some(task) = q.background.pop_front()
            {
                q.background_busy += 1;
                return Some(Job::Background(task));
            }
            q = self.ready.wait(q).unwrap();
        }
    }

    pub(super) fn retain_roster(&self, active: &[&str], mode: rucon_core::Mode) -> Vec<String> {
        let mut q = self.state.lock().unwrap();
        let keep = |r: &Request| mode == r.key.mode && active.contains(&r.key.player.0.as_ref());
        q.history.retain(&keep);
        for pass in &mut q.details {
            pass.retain(|job| keep(&job.request));
        }
        q.lookups.clear();
        let mut released = Vec::new();
        q.ranks.retain(|(player, _)| {
            if active.contains(&player.as_str()) {
                true
            } else {
                released.push(player.clone());
                false
            }
        });
        released
    }

    pub(super) fn detail_queue_empty(&self) -> bool {
        let q = self.state.lock().unwrap();
        !q.detail_busy && q.history.is_empty() && q.details.iter().all(VecDeque::is_empty)
    }

    pub(super) fn finish_detail(&self) {
        self.state.lock().unwrap().detail_busy = false;
        self.ready.notify_one();
    }

    pub(super) fn close(&self) {
        let mut q = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        q.closed = true;
        // Drop all queued senders and pending jobs to unblock consumers during shutdown.
        q.background.clear();
        q.lookups.clear();
        q.ranks.clear();
        q.history.clear();
        for pass in &mut q.details {
            pass.clear();
        }
        self.ready.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranks_precede_history_and_newer_detail_passes() {
        use super::super::{CareerKey, PlayerId};
        let queue = SharedQueue::new(4);
        let request = Request {
            key: CareerKey {
                player: PlayerId("player".into()),
                mode: rucon_core::Mode::Competitive,
            },
            generation: 0,
        };
        queue.push_background(Box::new(|| {}));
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
        queue.finish_detail();
        assert!(matches!(queue.pop(), Some(Job::Background(_))));
    }

    #[test]
    fn leaving_a_lobby_discards_its_queue_but_keeps_active_players() {
        use super::super::{CareerKey, PlayerId};
        let queue = SharedQueue::new(4);
        let mode = rucon_core::Mode::Competitive;
        for id in ["gone", "here"] {
            queue.push_rank(id.into(), "game".into());
            let request = Request {
                key: CareerKey {
                    player: PlayerId(id.into()),
                    mode,
                },
                generation: 1,
            };
            queue.push_history(request.clone());
            queue.push_detail(DetailJob {
                request,
                detail_id: id.into(),
                pass: 0,
            });
        }
        queue.push_lookup(Box::new(|| panic!("obsolete lookup")));
        assert_eq!(queue.retain_roster(&["here"], mode), ["gone"]);
        assert!(matches!(queue.pop(), Some(Job::Rank(id, _)) if id == "here"));
        assert!(matches!(queue.pop(), Some(Job::History(r)) if r.key.player.0.as_ref() == "here"));
        assert!(matches!(queue.pop(), Some(Job::Detail(d)) if d.detail_id == "here"));
    }

    #[test]
    fn close_cancels_pending_requests() {
        let queue = SharedQueue::new(4);
        queue.push_rank("player".into(), "match".into());
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        queue.push_background(Box::new(move || drop(tx)));
        queue.close();
        assert_eq!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        );
        assert!(queue.pop().is_none());
    }
}
