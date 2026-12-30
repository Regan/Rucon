use super::Preview;
use crate::{Career, HISTORY_LIMIT, Match, Mode, Phase, Player, TEAM_SIZE};

// These fictional records only enter the UI through an explicit preview action.
pub(super) fn sample(preview: Preview) -> Match {
    let phase = match preview {
        Preview::Select => Phase::Select,
        Preview::Live => Phase::Live,
    };
    let mut players = Vec::with_capacity(if phase == Phase::Select {
        TEAM_SIZE
    } else {
        2 * TEAM_SIZE
    });
    let rows = [
        (
            "Kestrel#007",
            "Jett",
            22,
            [17, 11, 3],
            1.24,
            57,
            250,
            31,
            72,
            24,
        ),
        (
            "Orbit#SUN",
            "Omen",
            21,
            [14, 12, 6],
            1.12,
            51,
            221,
            24,
            48,
            23,
        ),
        (
            "Nova#321",
            "Sova",
            20,
            [12, 13, 8],
            1.02,
            49,
            204,
            21,
            56,
            22,
        ),
        ("", "Sage", 0, [9, 11, 10], 0., 0, 0, 0, 0, 0),
        (
            "Halcyon#NXT",
            "Cypher",
            22,
            [10, 9, 4],
            1.08,
            54,
            216,
            27,
            38,
            23,
        ),
        (
            "Solstice#003",
            "Raze",
            23,
            [18, 10, 2],
            1.32,
            61,
            271,
            25,
            78,
            24,
        ),
        (
            "Pine#122",
            "Breach",
            20,
            [12, 14, 7],
            1.01,
            50,
            210,
            23,
            54,
            21,
        ),
        (
            "Muse#HEY",
            "Clove",
            21,
            [10, 13, 3],
            0.97,
            46,
            198,
            19,
            26,
            23,
        ),
        (
            "Koi#WAV",
            "Killjoy",
            19,
            [9, 12, 2],
            0.92,
            47,
            189,
            28,
            91,
            21,
        ),
        (
            "Ember#101",
            "Fade",
            22,
            [7, 13, 6],
            1.11,
            53,
            231,
            26,
            42,
            24,
        ),
    ];
    for (i, (name, agent, rank, kda, kd, win, acs, hs, games, peak)) in rows.into_iter().enumerate()
    {
        if i >= TEAM_SIZE && phase == Phase::Select {
            break;
        }
        players.push(Player {
            name: name.into(),
            agent: agent.into(),
            rank: (rank > 0).then_some(rank),
            teammate: i < TEAM_SIZE,
            local: i == 0,
            locked: i != 2 && i != 4,
            kda: (phase == Phase::Live).then_some(kda),
            career: Mode::QUEUES
                .into_iter()
                .enumerate()
                .filter(|_| games > 0)
                .map(|(j, mode)| {
                    let count = if j == 0 {
                        HISTORY_LIMIT
                    } else {
                        (8 + (i + j) % 13) as u16
                    };
                    let wins =
                        (f32::from(count) * ((win as f32 + (j as f32 * 1.7)) / 100.)).round();
                    Career {
                        mode,
                        rank: Some(rank),
                        kd: kd + 0.03 * j as f32,
                        win: (100. * wins / f32::from(count)).round() as u8,
                        acs: acs + 4 * j as u16,
                        hs: hs + j as u8,
                        games: count,
                        peak: Some(peak),
                    }
                })
                .collect(),
        });
    }
    Match {
        phase,
        mode: Mode::Competitive,
        map: "Ascent".into(),
        players,
        score: (phase == Phase::Live).then_some([8, 6]),
        ..Match::default()
    }
}
