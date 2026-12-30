use super::Preview;
use crate::{
    Career, HistoryEntry, HistoryState, Match, Mode, Outcome, Phase, Player, ScoreboardPlayer,
    Stats,
};

// Fictional players, only shown with the --preview or --select flags.
pub(super) fn sample(preview: Preview) -> Match {
    let phase = match preview {
        Preview::Select => Phase::Select,
        Preview::Live => Phase::Live,
    };
    let rows = [
        ("Kestrel#007", "Jett", false, Some(0), 22, Some(74), 24, 1.24, 60, 250, 31),
        ("Orbit#SUN", "Omen", false, Some(0), 21, Some(38), 23, 1.12, 50, 221, 24),
        ("Nova#321", "Sova", false, None, 20, Some(91), 22, 1.02, 50, 204, 21),
        ("Vesper#404", "Sage", true, None, 19, Some(15), 21, 0.98, 50, 196, 22),
        ("Halcyon#NXT", "Cypher", false, None, 22, Some(52), 23, 1.08, 40, 216, 27),
        ("Solstice#003", "Raze", false, Some(1), 24, Some(184), 27, 1.32, 70, 271, 25),
        ("Pine#122", "Breach", false, Some(1), 20, Some(44), 21, 1.01, 50, 210, 23),
        ("Muse#HEY", "Clove", false, Some(1), 21, Some(67), 23, 0.97, 40, 198, 19),
        ("Koi#WAV", "Killjoy", false, Some(2), 0, None, 0, 0., 0, 0, 0),
        ("Ember#101", "Fade", false, Some(2), 22, Some(12), 24, 1.11, 60, 231, 26),
    ];
    let players = rows
        .into_iter()
        .enumerate()
        .filter(|(i, _)| phase == Phase::Live || *i < 5)
        .map(|(i, (name, agent, hidden, party, rank, rr, peak, kd, win, acs, hs))| {
            Player {
                puuid: format!("sample-{i}"),
                name: name.into(),
                agent: agent.into(),
                local: i == 0,
                teammate: i < 5,
                locked: i != 2 && i != 4,
                hidden,
                party,
                rank: Some(rank),
                rr,
                peak: (peak > 0).then_some(peak),
                stats: if win == 0 {
                    Stats::Empty
                } else {
                    Stats::Ready(Career {
                        games: 5,
                        win,
                        kd,
                        acs,
                        hs,
                    })
                },
            }
        })
        .collect();
    Match {
        phase,
        mode: Mode::Competitive,
        map: "Ascent".into(),
        score: (phase == Phase::Live).then_some([8, 6]),
        players,
    }
}

pub(super) fn sample_history() -> HistoryState {
    let players = vec![
        ScoreboardPlayer {
            puuid: "p0".into(),
            name: "Kestrel#007".into(),
            agent: "Jett".into(),
            local: true,
            teammate: true,
            party: Some(0),
            rank: Some(22),
            kills: 24,
            deaths: 14,
            assists: 5,
            acs: 278,
            hs: 32,
            adr: 174,
        },
        ScoreboardPlayer {
            puuid: "p1".into(),
            name: "Orbit#SUN".into(),
            agent: "Omen".into(),
            local: false,
            teammate: true,
            party: Some(0),
            rank: Some(21),
            kills: 18,
            deaths: 15,
            assists: 9,
            acs: 224,
            hs: 25,
            adr: 146,
        },
        ScoreboardPlayer {
            puuid: "p2".into(),
            name: "Nova#321".into(),
            agent: "Sova".into(),
            local: false,
            teammate: true,
            party: None,
            rank: Some(20),
            kills: 15,
            deaths: 16,
            assists: 11,
            acs: 198,
            hs: 21,
            adr: 132,
        },
        ScoreboardPlayer {
            puuid: "p3".into(),
            name: "Solstice#003".into(),
            agent: "Raze".into(),
            local: false,
            teammate: false,
            party: Some(1),
            rank: Some(23),
            kills: 21,
            deaths: 17,
            assists: 4,
            acs: 252,
            hs: 28,
            adr: 161,
        },
        ScoreboardPlayer {
            puuid: "p4".into(),
            name: "Pine#122".into(),
            agent: "Breach".into(),
            local: false,
            teammate: false,
            party: Some(1),
            rank: Some(20),
            kills: 13,
            deaths: 18,
            assists: 8,
            acs: 174,
            hs: 19,
            adr: 115,
        },
    ];
    HistoryState::Ready(vec![
        HistoryEntry {
            match_id: "sample-m1".into(),
            map: "Ascent".into(),
            mode: Mode::Competitive,
            started_ms: 0,
            outcome: Outcome::Win,
            score: [13, 9],
            local_agent: "Jett".into(),
            local_kda: [24, 14, 5],
            local_acs: 278,
            local_hs: 32,
            local_rank: Some(22),
            players: players.clone(),
        },
        HistoryEntry {
            match_id: "sample-m2".into(),
            map: "Pearl".into(),
            mode: Mode::Swiftplay,
            started_ms: 0,
            outcome: Outcome::Loss,
            score: [3, 5],
            local_agent: "Clove".into(),
            local_kda: [9, 7, 3],
            local_acs: 245,
            local_hs: 27,
            local_rank: Some(22),
            players,
        },
    ])
}
