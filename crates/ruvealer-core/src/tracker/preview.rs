use super::Preview;
use crate::{Career, Match, Mode, Phase, Player, Stats};

// Fictional players, only shown with the --preview or --select flags.
pub(super) fn sample(preview: Preview) -> Match {
    let phase = match preview {
        Preview::Select => Phase::Select,
        Preview::Live => Phase::Live,
    };
    let rows = [
        ("Kestrel#007", "Jett", false, 22, 24, 1.24, 60, 250, 31),
        ("Orbit#SUN", "Omen", false, 21, 23, 1.12, 50, 221, 24),
        ("Nova#321", "Sova", false, 20, 22, 1.02, 50, 204, 21),
        ("Vesper#404", "Sage", true, 19, 21, 0.98, 50, 196, 22),
        ("Halcyon#NXT", "Cypher", false, 22, 23, 1.08, 40, 216, 27),
        ("Solstice#003", "Raze", false, 23, 24, 1.32, 70, 271, 25),
        ("Pine#122", "Breach", false, 20, 21, 1.01, 50, 210, 23),
        ("Muse#HEY", "Clove", false, 21, 23, 0.97, 40, 198, 19),
        ("Koi#WAV", "Killjoy", false, 0, 0, 0., 0, 0, 0),
        ("Ember#101", "Fade", false, 22, 24, 1.11, 60, 231, 26),
    ];
    let players = rows
        .into_iter()
        .enumerate()
        .filter(|(i, _)| phase == Phase::Live || *i < 5)
        .map(|(i, (name, agent, hidden, rank, peak, kd, win, acs, hs))| {
            Player {
                puuid: format!("sample-{i}"),
                name: name.into(),
                agent: agent.into(),
                local: i == 0,
                teammate: i < 5,
                locked: i != 2 && i != 4,
                hidden,
                rank: Some(rank),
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
