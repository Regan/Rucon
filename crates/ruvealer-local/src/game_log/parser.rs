use ruvealer_core::{MatchState, Mode, Phase};

pub(super) fn parse(game: &mut MatchState, line: &str) {
    if let Some((_, state)) = line.split_once("LogPlatformSessionManager: Loopstate changed from ")
    {
        let phase = match state.trim().split_once(" to ").map(|(_, s)| s) {
            Some("PREGAME") => Phase::Select,
            Some("INGAME") => Phase::Live,
            _ => Phase::Waiting,
        };
        *game = MatchState {
            phase,
            mode: if phase == Phase::Live {
                game.mode
            } else {
                Mode::Unknown
            },
            ..Default::default()
        };
    } else if line.contains("Log file closed")
        || line.contains("LogExit: Exiting")
        || line.contains("Broadcasting state changed to TransitionToMainMenu")
    {
        *game = MatchState::default();
    } else if game.phase != Phase::Waiting
        && (line.contains("Swiftplay_EoRCredits")
            || line.contains("SwiftPlay_GameMode_PrimaryAsset_C"))
    {
        game.mode = Mode::Swiftplay;
    } else if game.phase == Phase::Live {
        parse_live(game, line);
    }
}

fn parse_live(game: &mut MatchState, line: &str) {
    if let Some((_, value)) = line.split_once("AShooterGameState::OnRoundEnded for round '")
        && let Some((id, _)) = value.split_once('\'')
        && let Ok(n) = id.parse::<u16>()
    {
        game.completed = game.completed.max(n.saturating_add(1));
    } else if let Some((_, rest)) = line.split_once("LogMapLoadModel: Update: [Map Name: ") {
        let code = rest.split_whitespace().next().unwrap_or("");
        game.map = map_name(code);
    }
}

fn map_name(code: &str) -> &'static str {
    match code {
        "Ascent" => "Ascent",
        "Bonsai" => "Split",
        "Triad" => "Haven",
        "Duality" => "Bind",
        "Port" => "Icebox",
        "Foxtrot" => "Breeze",
        "Canyon" => "Fracture",
        "Pitt" => "Pearl",
        "Jam" => "Lotus",
        "Juliett" => "Sunset",
        "Infinity" => "Abyss",
        "Rook" => "Corrode",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env,
        fs::File,
        io::{BufRead, BufReader},
    };

    #[test]
    #[ignore = "set RUVEALER_REPLAY to a completed ShooterGame log containing a match"]
    fn replay() {
        let path = env::var_os("RUVEALER_REPLAY").expect("missing log");
        let reader = BufReader::new(File::open(path).unwrap());
        let mut log = MatchState::default();
        let mut transitions = [0; 3];
        let mut maps = 0;
        let mut ends = 0;
        for bytes in reader.split(b'\n') {
            let before = log.phase;
            let no_map = log.map.is_empty();
            let completed = log.completed;
            parse(&mut log, &String::from_utf8_lossy(&bytes.unwrap()));
            if log.completed > completed {
                ends += 1;
            }
            if log.phase != before {
                transitions[log.phase as usize] += 1;
            }
            if no_map && !log.map.is_empty() {
                maps += 1;
            }
        }
        println!(
            "Returns to menu, picks, match starts: {transitions:?}. Maps detected: {maps}. Round ends: {ends}."
        );
        assert!(transitions.iter().all(|&n| n > 0));
        assert_eq!(log.phase, Phase::Waiting);
    }

    #[test]
    fn match_cycle_and_dodge() {
        let mut log = MatchState::default();
        for (state, expected) in [
            ("MENUS to PREGAME", Phase::Select),
            ("PREGAME to MENUS", Phase::Waiting),
            ("MENUS to PREGAME", Phase::Select),
            ("PREGAME to INGAME", Phase::Live),
        ] {
            parse(
                &mut log,
                &format!("[x]LogPlatformSessionManager: Loopstate changed from {state}\r\n"),
            );
            assert_eq!(log.phase, expected);
        }
        parse(
            &mut log,
            "LogMapLoadModel: Update: [Map Name: Triad | Changed: TRUE]",
        );
        assert_eq!(log.map, "Haven");
        parse(
            &mut log,
            "LogShooterGameState: Warning: AShooterGameState::OnRoundEnded for round '7'",
        );
        assert_eq!(log.completed, 8);
        parse(&mut log, "Log file closed");
        assert_eq!(log.completed, 0);
        assert_eq!(log.phase, Phase::Waiting);
        assert!(log.map.is_empty());
    }

    #[test]
    fn mode_requires_an_explicit_marker_and_resets_at_menu() {
        let mut log = MatchState::default();
        parse(
            &mut log,
            "LogPlatformSessionManager: Loopstate changed from MENUS to PREGAME",
        );
        parse(
            &mut log,
            "UCompetitiveSeason::GetCompetitiveTierDataForTier",
        );
        assert_eq!(log.mode, Mode::Unknown);
        parse(&mut log, "SwiftPlay_GameMode_PrimaryAsset_C");
        assert_eq!(log.mode, Mode::Swiftplay);
        parse(
            &mut log,
            "LogPlatformSessionManager: Loopstate changed from PREGAME to MENUS",
        );
        assert_eq!(log.mode, Mode::Unknown);
    }
}
