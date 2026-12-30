use super::*;
use crate::{Mode, Phase};

fn update(phase: Phase) -> Update {
    Update {
        game: Match {
            phase,
            mode: Mode::Swiftplay,
            ..Default::default()
        },
        connection: Connection::Connected,
    }
}

#[test]
fn identical_updates_do_not_redraw() {
    let mut tracker = Tracker::default();
    assert!(tracker.receive(update(Phase::Live)));
    assert!(!tracker.receive(update(Phase::Live)));
    assert_eq!(tracker.connection(), &Connection::Connected);
}

#[test]
fn a_real_phase_transition_discards_the_preview() {
    let mut tracker = Tracker::new(Some(Preview::Live));
    assert_eq!(tracker.game().players.len(), 10);
    assert!(tracker.game().players.iter().all(|p| p.tracker_url().is_some() || p.hidden));
    assert!(tracker.receive(update(Phase::Select)));
    assert!(!tracker.previewing());
    assert!(tracker.game().players.is_empty());
}

#[test]
fn updates_behind_a_preview_are_kept_without_redrawing() {
    let mut tracker = Tracker::new(Some(Preview::Select));
    assert_eq!(tracker.game().players.len(), 5);
    let mut next = update(Phase::Waiting);
    next.connection = Connection::GameClosed;
    assert!(!tracker.receive(next));
    assert!(tracker.previewing());
    assert_eq!(tracker.connection(), &Connection::GameClosed);
}
