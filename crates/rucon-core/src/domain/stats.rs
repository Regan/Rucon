/// Recent completed matches aggregated per player and queue.
pub const HISTORY_LIMIT: usize = 5;

/// Aggregated statistics over a player's most recent matches in a single queue.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Career {
    pub games: u16,
    pub win: u8,
    pub kd: f32,
    pub acs: u16,
    /// Headshot percentage when hit locations were recorded; `None` if zero hits exist.
    pub hs: Option<u8>,
}

/// One player's combat summary from a single completed match.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CompletedGame {
    pub won: bool,
    pub kills: u32,
    pub deaths: u32,
    pub rounds: u32,
    pub score: u32,
    pub headshots: u32,
    pub bodyshots: u32,
    pub legshots: u32,
}

/// Rounded percentage clamped to `0..=100` (returns `0` when `total == 0`).
#[must_use]
pub fn percent(part: u64, total: u64) -> u8 {
    if total == 0 {
        return 0;
    }
    if part >= total {
        return 100;
    }
    let total = u128::from(total);
    let rounded = (u128::from(part) * 100 + total / 2) / total;
    u8::try_from(rounded.min(100)).unwrap_or(100)
}

/// Rounded per-round average clamped to `u16::MAX`.
#[must_use]
pub fn per_round(total: u64, rounds: u64) -> u16 {
    let rounds = u128::from(rounds.max(1));
    let rounded = (u128::from(total) + rounds / 2) / rounds;
    u16::try_from(rounded).unwrap_or(u16::MAX)
}

/// Aggregates newest-first completed games. K/D, ACS, and HS% are weighted by totals.
#[must_use]
pub fn summarize(games: &[CompletedGame]) -> Option<Career> {
    let mut count = 0u64;
    let mut wins = 0u64;
    let mut kills = 0u64;
    let mut deaths = 0u64;
    let mut rounds = 0u64;
    let mut score = 0u64;
    let mut headshots = 0u64;
    let mut bodyshots = 0u64;
    let mut legshots = 0u64;

    for g in games.iter().filter(|g| g.rounds > 0).take(HISTORY_LIMIT) {
        count += 1;
        wins += u64::from(g.won);
        kills += u64::from(g.kills);
        deaths += u64::from(g.deaths);
        rounds += u64::from(g.rounds);
        score += u64::from(g.score);
        headshots += u64::from(g.headshots);
        bodyshots += u64::from(g.bodyshots);
        legshots += u64::from(g.legshots);
    }
    if count == 0 {
        return None;
    }
    let hits = headshots + bodyshots + legshots;
    Some(Career {
        games: u16::try_from(count).unwrap_or(u16::MAX),
        win: percent(wins, count),
        kd: (kills as f64 / deaths.max(1) as f64) as f32,
        acs: per_round(score, rounds),
        hs: (hits > 0).then(|| percent(headshots, hits)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_are_weighted_by_rounds_and_hits() {
        let c = summarize(&[
            CompletedGame {
                won: true,
                kills: 18,
                deaths: 10,
                rounds: 20,
                score: 5000,
                headshots: 20,
                bodyshots: 50,
                legshots: 10,
            },
            CompletedGame {
                kills: 6,
                deaths: 10,
                rounds: 10,
                score: 1000,
                headshots: 10,
                bodyshots: 9,
                legshots: 1,
                ..Default::default()
            },
        ])
        .unwrap();
        assert_eq!((c.games, c.win, c.acs, c.hs), (2, 50, 200, Some(30)));
        assert!((c.kd - 1.2).abs() < 0.001);
    }

    #[test]
    fn only_newest_games_with_rounds_count_and_zero_hits_yield_none_hs() {
        let mut games = vec![CompletedGame::default()];
        games.extend((0..15).map(|i| CompletedGame {
            won: i < HISTORY_LIMIT,
            kills: 1,
            rounds: 1,
            ..Default::default()
        }));
        let c = summarize(&games).unwrap();
        assert_eq!(
            (c.games as usize, c.win, c.kd, c.hs),
            (HISTORY_LIMIT, 100, HISTORY_LIMIT as f32, None)
        );
        assert!(summarize(&[CompletedGame::default()]).is_none());
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(5, 0), 0);
    }

    #[test]
    fn percent_and_per_round_clamp_without_overflow() {
        assert_eq!(percent(u64::MAX, u64::MAX), 100);
        assert_eq!(percent(u64::MAX, 10), 100);
        assert_eq!(percent(u64::MAX / 2, u64::MAX), 50);
        assert_eq!(per_round(0, 0), 0);
        assert_eq!(per_round(5, 2), 3);
        assert_eq!(per_round(u64::MAX, 1), u16::MAX);
        assert_eq!(per_round(u64::MAX, u64::MAX), 1);
    }
}
