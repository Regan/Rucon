use super::*;
use crate::domain::Mode;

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
fn leaving_live_clears_the_roster_and_reveal_state() {
    let mut tracker = Tracker::default();
    let mut next = update(Phase::Live);
    next.game.players.push(crate::Player::default());
    tracker.receive(next);
    tracker.dispatch(Action::ToggleReveal);
    tracker.receive(update(Phase::Waiting));
    assert!(!tracker.revealed());
    assert!(tracker.game().players.is_empty());
}

#[test]
fn reveal_survives_select_to_live_and_resets_in_menus() {
    let mut tracker = Tracker::default();
    tracker.receive(update(Phase::Select));
    tracker.dispatch(Action::ToggleReveal);
    assert!(tracker.revealed());
    tracker.receive(update(Phase::Live));
    assert!(tracker.revealed());
    tracker.receive(update(Phase::Waiting));
    assert!(!tracker.revealed());
}

#[test]
fn history_tab_and_match_selection_work_independently_of_live_phase() {
    let mut tracker = Tracker::default();
    let mut next = update(Phase::Live);
    next.history = HistoryState::Ready(vec![
        crate::HistoryEntry {
            match_id: "m1".into(),
            ..Default::default()
        }
        .into(),
    ])
    .into();
    tracker.receive(next);
    assert_eq!(tracker.tab(), Tab::Live);
    assert!(!tracker.history().entries().is_empty());
    let first_id = tracker.history().entries()[0].match_id.clone();
    tracker.dispatch(Action::OpenMatch(first_id.clone()));
    assert_eq!(tracker.tab(), Tab::History);
    assert_eq!(tracker.selected_match(), Some(first_id.as_str()));
    tracker.dispatch(Action::CloseMatch);
    assert_eq!(tracker.selected_match(), None);
    tracker.dispatch(Action::OpenMatch(first_id));
    tracker.dispatch(Action::SetTab(Tab::Live));
    assert_eq!(tracker.tab(), Tab::Live);
    assert_eq!(tracker.selected_match(), None);
}

#[test]
fn shared_history_survives_score_updates() {
    let mut tracker = Tracker::default();
    let mut next = update(Phase::Live);
    next.history = HistoryState::Ready(vec![crate::HistoryEntry::default().into()]).into();
    let original = next.history.clone();
    tracker.receive(next.clone());
    next.game.score = Some([2, 0]);
    assert!(tracker.receive(next));
    assert!(std::ptr::eq(tracker.history(), original.as_ref()));
}

#[test]
fn history_updates_do_not_invalidate_overlay() {
    let mut tracker = Tracker::default();
    tracker.receive(update(Phase::Live));
    let before = tracker.roster_revision();
    let mut next = update(Phase::Live);
    next.history = HistoryState::Loading(vec![]).into();
    assert!(tracker.receive(next));
    assert_eq!(tracker.roster_revision(), before);
    tracker.dispatch(Action::ToggleReveal);
    assert_ne!(tracker.roster_revision(), before);
}
