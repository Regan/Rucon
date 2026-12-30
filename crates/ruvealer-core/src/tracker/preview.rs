use super::Preview;
use crate::{Career, Match, Mode, Phase, Player, Stats};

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
                        games: 10,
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
