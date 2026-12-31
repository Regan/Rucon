use rucon_core::{Connection, Match, Mode, Phase, Player, Stats, Tracker, Update};

fn connected(phase: Phase, mode: Mode, count: usize) -> Update {
    let players = (0..count)
        .map(|i| Player {
            puuid: format!("player-{i}"),
            teammate: i < 5,
            stats: Stats::Loading,
            ..Default::default()
        })
        .collect();
    Update {
        game: Match {
            phase,
            mode,
            players,
            ..Default::default()
        }
        .into(),
        connection: Connection::Connected,
        ..Default::default()
    }
}

#[test]
fn dodge_disconnect_and_reconnect_do_not_restore_previous_players() {
    let mut tracker = Tracker::default();
    for (phase, mode, count) in [
        (Phase::Select, Mode::Competitive, 5),
        (Phase::Waiting, Mode::Unknown, 0),
        (Phase::Select, Mode::Swiftplay, 5),
        (Phase::Live, Mode::Swiftplay, 10),
    ] {
        assert!(tracker.receive(connected(phase, mode, count)));
        assert_eq!(tracker.game().players.len(), count);
        assert_eq!(tracker.game().mode, mode);
    }
    assert!(tracker.receive(Update {
        connection: Connection::ClientClosed,
        ..Default::default()
    }));
    assert!(tracker.game().players.is_empty());
    let reconnected = connected(Phase::Live, Mode::Deathmatch, 12);
    assert!(tracker.receive(reconnected.clone()));
    assert!(!tracker.receive(reconnected));
    assert!(tracker.game().mode.is_ffa());
    assert_eq!(tracker.game().mode.career_mode(), Mode::Competitive);
}
