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
        ..Default::default()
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
    assert!(tracker.game().has_revealable_hidden());
    assert!(
        tracker
            .game()
            .players
            .iter()
            .all(|p| p.tracker_url(false).is_some() || p.hidden)
    );
    assert!(
        tracker
            .game()
            .players
            .iter()
            .all(|p| p.tracker_url(true).is_some())
    );
    tracker.toggle_reveal();
    assert!(tracker.revealed());
    assert!(tracker.receive(update(Phase::Select)));
    assert!(!tracker.previewing());
    assert!(!tracker.revealed());
    assert!(tracker.game().players.is_empty());
}

#[test]
fn reveal_survives_select_to_live_and_resets_in_menus() {
    let mut tracker = Tracker::default();
    tracker.receive(update(Phase::Select));
    tracker.toggle_reveal();
    assert!(tracker.revealed());
    tracker.receive(update(Phase::Live));
    assert!(tracker.revealed());
    tracker.receive(update(Phase::Waiting));
    assert!(!tracker.revealed());
}

#[test]
fn history_tab_and_match_selection_work_independently_of_live_phase() {
    let mut tracker = Tracker::new(Some(Preview::Live));
    assert_eq!(tracker.tab(), Tab::Live);
    assert!(!tracker.history().entries().is_empty());
    let first_id = tracker.history().entries()[0].match_id.clone();
    tracker.open_match(first_id.clone());
    assert_eq!(tracker.tab(), Tab::History);
    assert_eq!(tracker.selected_match(), Some(first_id.as_str()));
    tracker.close_match();
    assert_eq!(tracker.selected_match(), None);
    tracker.open_match(first_id);
    tracker.set_tab(Tab::Live);
    assert_eq!(tracker.tab(), Tab::Live);
    assert_eq!(tracker.selected_match(), None);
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
