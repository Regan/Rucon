//! Benchmark the streaming `RoundTotals` match-details JSON decoder directly.
#[allow(dead_code, unused_imports)]
#[path = "../src/dto/match_data.rs"]
mod match_data;

use match_data::MatchDetailsResponse;
use std::{fmt::Write, hint::black_box, time::Instant};

fn sample_match_json() -> String {
    let mut json = String::with_capacity(64 * 1024);
    json.push_str(
        r#"{"matchInfo":{"matchId":"bench-match","mapId":"/Game/Maps/Ascent/Ascent","queueID":"competitive","gameStartMillis":1700000000000},"players":["#,
    );
    for p in 0..10 {
        if p > 0 {
            json.push(',');
        }
        let team = if p < 5 { "Blue" } else { "Red" };
        let _ = write!(
            json,
            r#"{{"subject":"player-{p}","gameName":"Player{p}","tagLine":"000{p}","teamId":"{team}","partyId":"party-{}","competitiveTier":18,"stats":{{"score":4200,"roundsPlayed":24,"kills":18,"deaths":15,"assists":5}}}}"#,
            p / 2
        );
    }
    json.push_str(r#"],"teams":[{"teamId":"Blue","won":true,"roundsWon":13},{"teamId":"Red","won":false,"roundsWon":11}],"roundResults":["#);
    for r in 0..24 {
        if r > 0 {
            json.push(',');
        }
        json.push_str(r#"{"playerStats":["#);
        for p in 0..10 {
            if p > 0 {
                json.push(',');
            }
            let _ = write!(
                json,
                r#"{{"subject":"player-{p}","damage":[{{"damage":80,"headshots":1,"bodyshots":1,"legshots":0}},{{"damage":45,"headshots":0,"bodyshots":1,"legshots":1}}]}}"#
            );
        }
        json.push_str("]}");
    }
    json.push_str("]}");
    json
}

fn main() {
    let payload = sample_match_json();
    let iterations = 200;
    let mut samples = Vec::with_capacity(5);
    let mut check_damage = 0;

    for _ in 0..5 {
        let start = Instant::now();
        for _ in 0..iterations {
            let parsed: MatchDetailsResponse = serde_json::from_str(black_box(&payload)).unwrap();
            check_damage = black_box(parsed.combat_totals("player-0").damage);
        }
        samples.push(start.elapsed() / iterations);
    }
    samples.sort_unstable();
    println!(
        "24-round MatchDetails decode ({} bytes)  {:?} median",
        payload.len(),
        samples[2]
    );
    assert_eq!(check_damage, 24 * (80 + 45));
}
