//! Run with cargo bench -p rucon-core --bench tracker. Timings are local diagnostics.
use rucon_core::{
    CompletedGame, Connection, HISTORY_LIMIT, HistoryEntry, HistoryState, Match, Mode, Phase,
    Player, ScoreboardPlayer, Stats, Tracker, Update, assign_parties, summarize,
};
use std::{
    collections::{HashMap, HashSet},
    hint::black_box,
    sync::Arc,
    time::Instant,
};

fn bench(label: &str, iterations: u32, mut run: impl FnMut()) {
    for _ in 0..100 {
        run();
    }
    let mut times = std::array::from_fn::<_, 5, _>(|_| {
        let start = Instant::now();
        for _ in 0..iterations {
            run();
        }
        start.elapsed() / iterations
    });
    times.sort_unstable();
    println!("{label}  {:?} median per operation", times[2]);
}

fn main() {
    let games = [CompletedGame {
        rounds: 20,
        kills: 17,
        deaths: 10,
        score: 4250,
        headshots: 13,
        bodyshots: 30,
        ..Default::default()
    }; HISTORY_LIMIT];
    bench("Career, five games", 100_000, || {
        black_box(summarize(black_box(&games)));
    });
    let player = ScoreboardPlayer {
        puuid: "player".into(),
        agent: "Jett".into(),
        ..Default::default()
    };
    let entry = Arc::new(HistoryEntry {
        players: vec![player; 10],
        ..Default::default()
    });
    let history = Arc::new(HistoryState::Ready(vec![entry; 12]));
    bench("Share twelve scoreboards", 100_000, || {
        black_box(Arc::clone(black_box(&history)));
    });
    let ids = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let local_party = HashSet::from(["a".to_owned(), "b".to_owned()]);
    let presence = HashMap::new();
    let career = summarize(&games).unwrap();
    let mut tracker = Tracker::default();
    let sample_players: Vec<Player> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| Player {
            puuid: (*id).into(),
            agent: "Jett".into(),
            teammate: i < 5,
            stats: Stats::Ready(career),
            ..Default::default()
        })
        .collect();
    let base_match = Match {
        players: sample_players.into(),
        phase: Phase::Live,
        mode: Mode::Competitive,
        score: Some([4, 3]),
        ..Default::default()
    };
    let mut round = 0u16;
    bench("Tracker::receive 10-player score update", 50_000, || {
        round = round.wrapping_add(1);
        let mut next = base_match.clone();
        next.score = Some([round % 13, round.wrapping_add(1) % 13]);
        black_box(tracker.receive(Update {
            game: Arc::new(next),
            connection: Connection::Connected,
            history: Arc::clone(&history),
            ..Default::default()
        }));
    });
    bench("Build ten roster rows with party grouping", 10_000, || {
        let mut players = Vec::with_capacity(10);
        let mut next = 0;
        for (team, members) in black_box(&ids).chunks(5).enumerate() {
            let (order, groups) =
                assign_parties(members, "a", &local_party, &presence, &[(2, 3)], &mut next);
            players.extend(order.into_iter().map(|i| Player {
                puuid: members[i].into(),
                agent: "Jett".into(),
                teammate: team == 0,
                party: groups[i],
                stats: Stats::Ready(career),
                ..Default::default()
            }));
        }
        black_box(Match {
            players: players.into(),
            phase: Phase::Live,
            mode: Mode::Competitive,
            ..Default::default()
        });
    });
}
