use super::*;
use crate::domain::{Mode, Phase};

fn update(phase: Phase) -> Update {
    Update {
        game: Match {
            phase,
            mode: Mode::Swiftplay,
            ..Default::default()
        }
        .into(),
        connection: Connection::Connected,
        ..Default::default()
    }
}

#[test]
fn dismissing_the_display_warning_lasts_until_the_display_mode_changes() {
    let mut tracker = Tracker::default();
    let mut next = update(Phase::Select);
    next.display_mode = DisplayMode::Fullscreen;
    tracker.receive(next.clone());
    assert!(tracker.show_display_warning());
    let before = tracker.roster_revision();
    tracker.dispatch(Action::DismissDisplayWarning);
    assert!(!tracker.show_display_warning());
    assert!(!tracker.display_mode().supports_overlay());
    assert_eq!(tracker.roster_revision(), before);
    tracker.dispatch(Action::SetTab(Tab::History));
    std::sync::Arc::make_mut(&mut next.game).phase = Phase::Live;
    tracker.receive(next.clone());
    assert!(!tracker.show_display_warning());
    next.display_mode = DisplayMode::Windowed;
    tracker.receive(next.clone());
    assert!(tracker.show_display_warning());
    tracker.dispatch(Action::DismissDisplayWarning);
    next.display_mode = DisplayMode::WindowedFullscreen;
    tracker.receive(next.clone());
    assert!(!tracker.show_display_warning());
    next.display_mode = DisplayMode::Windowed;
    tracker.receive(next);
    assert!(tracker.show_display_warning());
}

#[test]
fn identical_updates_do_not_redraw() {
    let mut tracker = Tracker::default();
    assert!(tracker.receive(update(Phase::Live)));
    assert!(!tracker.receive(update(Phase::Live)));
    assert_eq!(tracker.connection(), &Connection::Connected);
}

#[test]
fn leaving_live_clears_the_roster() {
    let mut tracker = Tracker::default();
    let mut next = update(Phase::Live);
    std::sync::Arc::make_mut(&mut next.game).players = [crate::Player::default()].into();
    tracker.receive(next);
    tracker.receive(update(Phase::Waiting));
    assert!(tracker.game().players.is_empty());
}

#[test]
fn level_changes_invalidate_the_overlay() {
    let mut tracker = Tracker::default();
    let mut next = update(Phase::Select);
    std::sync::Arc::make_mut(&mut next.game).players = [crate::Player::default()].into();
    tracker.receive(next.clone());
    let before = tracker.roster_revision();
    std::sync::Arc::make_mut(&mut std::sync::Arc::make_mut(&mut next.game).players)[0]
        .account_level = Some(127);
    assert!(tracker.receive(next));
    assert_ne!(tracker.roster_revision(), before);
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
    std::sync::Arc::make_mut(&mut next.game).score = Some([2, 0]);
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
}

#[test]
fn hidden_tab_keeps_latest_data_without_redrawing_the_active_view() {
    let mut tracker = Tracker::default();
    let mut next = update(Phase::Live);
    tracker.receive(next.clone());
    let live = tracker.main_revision();
    next.history = HistoryState::Loading(vec![]).into();
    assert!(tracker.receive(next.clone()));
    assert_eq!(tracker.main_revision(), live);
    tracker.dispatch(Action::SetTab(Tab::History));
    assert_eq!(tracker.history(), next.history.as_ref());
    let history = tracker.main_revision();
    let overlay = tracker.roster_revision();
    std::sync::Arc::make_mut(&mut next.game).score = Some([7, 2]);
    tracker.receive(next.clone());
    assert_eq!(tracker.main_revision(), history);
    assert_ne!(tracker.roster_revision(), overlay);
    std::sync::Arc::make_mut(&mut next.game).phase = Phase::Waiting;
    tracker.receive(next);
    assert_ne!(tracker.main_revision(), history);
}

#[test]
fn selected_match_clears_on_disconnect_or_when_dropped_from_ready_history() {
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
    tracker.receive(next.clone());
    tracker.dispatch(Action::OpenMatch("m1".into()));
    assert_eq!(tracker.selected_match(), Some("m1"));

    let mut interrupted = next.clone();
    interrupted.history = HistoryState::Partial(next.history.entries().to_vec()).into();
    tracker.receive(interrupted);
    assert_eq!(tracker.selected_match(), Some("m1"));
    assert!(tracker.history().find("m1").is_some());

    // Dropped from Ready history -> cleared.
    let mut refreshed = next.clone();
    refreshed.history = HistoryState::Ready(vec![
        crate::HistoryEntry {
            match_id: "m2".into(),
            ..Default::default()
        }
        .into(),
    ])
    .into();
    tracker.receive(refreshed);
    assert_eq!(tracker.selected_match(), None);

    // Re-open m1, then disconnect -> cleared.
    tracker.receive(next);
    tracker.dispatch(Action::OpenMatch("m1".into()));
    assert_eq!(tracker.selected_match(), Some("m1"));
    tracker.receive(Update {
        connection: Connection::GameClosed,
        ..Default::default()
    });
    assert_eq!(tracker.selected_match(), None);
}

#[test]
fn clearing_selected_match_bumps_main_revision_and_handles_partial_and_error_states() {
    let mut tracker = Tracker::default();
    let mut next = update(Phase::Live);
    let m1: std::sync::Arc<crate::HistoryEntry> = crate::HistoryEntry {
        match_id: "m1".into(),
        ..Default::default()
    }
    .into();
    let m2: std::sync::Arc<crate::HistoryEntry> = crate::HistoryEntry {
        match_id: "m2".into(),
        ..Default::default()
    }
    .into();
    next.history = HistoryState::Ready(vec![m1.clone()]).into();
    tracker.receive(next.clone());
    tracker.dispatch(Action::OpenMatch("m1".into()));
    let rev = tracker.main_revision();
    // No-op dispatch must not bump main_revision.
    tracker.dispatch(Action::OpenMatch("m1".into()));
    assert_eq!(tracker.main_revision(), rev);

    // Partial history omitting m1 clears selected_match.
    let mut partial = next.clone();
    partial.history = HistoryState::Partial(vec![m2]).into();
    tracker.receive(partial);
    assert_eq!(tracker.selected_match(), None);
    assert_ne!(tracker.main_revision(), rev);

    // Error connection with unchanged connection/history but game change clears selected_match AND bumps revision.
    let mut err_state = next.clone();
    err_state.connection = Connection::Error("timeout".into());
    tracker.receive(err_state.clone());
    tracker.dispatch(Action::OpenMatch("m1".into()));
    let before_clear = tracker.main_revision();
    std::sync::Arc::make_mut(&mut err_state.game).score = Some([1, 0]);
    tracker.receive(err_state);
    assert_eq!(tracker.selected_match(), None);
    assert_ne!(tracker.main_revision(), before_clear);
}
