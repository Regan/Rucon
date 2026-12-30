use crate::Career;

/// Recent matches used per player and queue.
pub const HISTORY_LIMIT: usize = 5;

/// One player's line from a completed match.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Game {
    pub won: bool,
    pub kills: u32,
    pub deaths: u32,
    pub rounds: u32,
    pub score: u32,
    pub headshots: u32,
    pub bodyshots: u32,
    pub legshots: u32,
}

fn percent(part: u64, total: u64) -> u8 {
    ((part * 100 + total / 2) / total.max(1)).min(100) as u8
}

/// Aggregates newest-first games. K/D, ACS and HS% are weighted by totals.
pub fn summarize(games: &[Game]) -> Option<Career> {
    let games: Vec<_> = games
        .iter()
        .filter(|g| g.rounds > 0)
        .take(HISTORY_LIMIT)
        .collect();
    if games.is_empty() {
        return None;
    }
    let sum = |f: fn(&Game) -> u32| games.iter().map(|g| u64::from(f(g))).sum::<u64>();
    let (kills, deaths, rounds) = (sum(|g| g.kills), sum(|g| g.deaths), sum(|g| g.rounds));
    let hits = sum(|g| g.headshots + g.bodyshots + g.legshots);
    Some(Career {
        games: games.len() as u16,
        win: percent(sum(|g| u32::from(g.won)), games.len() as u64),
        kd: kills as f32 / deaths.max(1) as f32,
        acs: ((sum(|g| g.score) + rounds / 2) / rounds).min(u64::from(u16::MAX)) as u16,
        hs: percent(sum(|g| g.headshots), hits),
    })
}

/// Seasons before Ascendant was added used 21-23 for Immortal and 24 for Radiant.
pub fn normalize_tier(tier: u8, before_ascendant: bool) -> Option<u8> {
    let tier = if before_ascendant && (21..=24).contains(&tier) {
        tier + 3
    } else {
        tier
    };
    (3..=27).contains(&tier).then_some(tier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_are_weighted_by_rounds_and_hits() {
        let c = summarize(&[
            Game {
                won: true,
                kills: 18,
                deaths: 10,
                rounds: 20,
                score: 5000,
                headshots: 20,
                bodyshots: 50,
                legshots: 10,
            },
            Game {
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
        assert_eq!((c.games, c.win, c.acs, c.hs), (2, 50, 200, 30));
        assert!((c.kd - 1.2).abs() < 0.001);
    }

    #[test]
    fn only_the_newest_games_with_rounds_count() {
        let mut games = vec![Game::default()];
        games.extend((0..15).map(|i| Game {
            won: i < HISTORY_LIMIT,
            kills: 1,
            rounds: 1,
            ..Default::default()
        }));
        let c = summarize(&games).unwrap();
        assert_eq!(
            (c.games as usize, c.win, c.kd),
            (HISTORY_LIMIT, 100, HISTORY_LIMIT as f32)
        );
        assert!(summarize(&[Game::default()]).is_none());
    }

    #[test]
    fn legacy_tiers_are_remapped() {
        assert_eq!(normalize_tier(24, true), Some(27));
        assert_eq!(normalize_tier(21, true), Some(24));
        assert_eq!(normalize_tier(21, false), Some(21));
        assert_eq!(normalize_tier(2, false), None);
        assert_eq!(normalize_tier(0, true), None);
    }
}
