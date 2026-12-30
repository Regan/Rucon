use super::*;

fn update(phase: Phase) -> Update {
    Update {
        game: Match {
            phase,
            mode: Mode::Swiftplay,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn mode_override_survives_lock_in_but_resets_on_return_to_menu() {
    let mut tracker = Tracker::default();
    tracker.receive(update(Phase::Select));
    assert_eq!(tracker.view(), StatView::Career);
    assert_eq!(tracker.mode(), Mode::Swiftplay);
    tracker.dispatch(Action::SelectMode(Some(Mode::Unrated)));
    tracker.dispatch(Action::ToggleMask);
    tracker.dispatch(Action::ToggleHelp);
    tracker.receive(update(Phase::Live));
    assert_eq!(tracker.panel(), Panel::Roster);
    assert_eq!(tracker.view(), StatView::Scoreboard);
    assert_eq!(tracker.mode(), Mode::Unrated);
    tracker.receive(Update::default());
    assert!(tracker.auto_mode() && tracker.masked());
    assert_eq!(tracker.panel(), Panel::Waiting);
}

#[test]
fn a_real_phase_transition_discards_all_preview_data() {
    let mut tracker = Tracker::new(Some(Preview::Live));
    assert_eq!(tracker.game().players.len(), 10);
    assert_eq!(tracker.poll_interval(), Duration::from_secs(1));
    tracker.dispatch(Action::Preview(Preview::Select));
    assert_eq!(tracker.game().players.len(), 5);
    tracker.dispatch(Action::SelectMode(Some(Mode::Premier)));
    assert!(tracker.receive(update(Phase::Select)));
    assert!(!tracker.previewing());
    assert_eq!(tracker.mode(), Mode::Swiftplay);
    assert!(tracker.game().players.is_empty());
    assert_eq!(tracker.poll_interval(), Duration::from_millis(350));
}

#[test]
fn updates_behind_preview_are_available_on_exit_without_redrawing() {
    let mut tracker = Tracker::default();
    assert!(tracker.receive(update(Phase::Live)));
    assert!(!tracker.receive(update(Phase::Live)));
    tracker.dispatch(Action::Preview(Preview::Select));
    let mut next = update(Phase::Live);
    next.game.completed = 8;
    assert!(!tracker.receive(next));
    tracker.dispatch(Action::ExitPreview);
    assert_eq!(tracker.game().completed, 8);
    assert_eq!(tracker.game().phase, Phase::Live);
}

#[test]
fn closing_help_returns_to_the_mode_picker() {
    let mut tracker = Tracker::new(Some(Preview::Select));
    tracker.dispatch(Action::OpenModes);
    tracker.dispatch(Action::ToggleHelp);
    assert_eq!(tracker.panel(), Panel::Help);
    tracker.dispatch(Action::ToggleHelp);
    assert_eq!(tracker.panel(), Panel::Modes);
    tracker.dispatch(Action::CloseModes);
    assert_eq!(tracker.panel(), Panel::Roster);
}
