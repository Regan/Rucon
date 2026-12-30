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

/// Rounded percentage clamped to `0..=100`.
#[must_use]
pub fn percent(part: u64, total: u64) -> u8 {
    let rounded = (part * 100 + total / 2) / total.max(1);
    u8::try_from(rounded.min(100)).unwrap_or(100)
}

/// Rounded per-round average clamped to `u16::MAX`.
#[must_use]
pub fn per_round(total: u64, rounds: u64) -> u16 {
    let rounds = rounds.max(1);
    let rounded = (total + rounds / 2) / rounds;
    u16::try_from(rounded).unwrap_or(u16::MAX)
}

/// Aggregates newest-first completed games. K/D, ACS, and HS% are weighted by totals.
#[must_use]
pub fn summarize(games: &[CompletedGame]) -> Option<Career> {
    let games: Vec<_> = games
        .iter()
        .filter(|g| g.rounds > 0)
        .take(HISTORY_LIMIT)
        .collect();
    if games.is_empty() {
        return None;
    }
    let sum = |f: fn(&CompletedGame) -> u32| games.iter().map(|g| u64::from(f(g))).sum::<u64>();
    let (kills, deaths, rounds) = (sum(|g| g.kills), sum(|g| g.deaths), sum(|g| g.rounds));
    let headshots = sum(|g| g.headshots);
    let hits = headshots + sum(|g| g.bodyshots) + sum(|g| g.legshots);
    Some(Career {
        games: u16::try_from(games.len()).unwrap_or(u16::MAX),
        win: percent(sum(|g| u32::from(g.won)), games.len() as u64),
        kd: (kills as f64 / deaths.max(1) as f64) as f32,
        acs: per_round(sum(|g| g.score), rounds),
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
    }
}
