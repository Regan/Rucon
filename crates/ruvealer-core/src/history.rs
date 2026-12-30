use crate::{Career, Mode};
use std::{cmp::Reverse, collections::HashMap};

pub const HISTORY_LIMIT: u16 = 20;

#[derive(Debug, Default)]
pub struct Game {
    pub mode: Mode,
    pub timestamp: u64,
    pub won: bool,
    pub kills: u16,
    pub deaths: u16,
    pub rounds: u16,
    pub score: u32,
    pub headshots: u16,
    pub bodyshots: u16,
    pub legshots: u16,
}

pub enum Profile {
    History {
        opted_in: bool,
        rank: Option<u8>,
        peak: Option<u8>,
        matches: Vec<Game>,
    },
    Summary {
        opted_in: bool,
        career: Career,
    },
}

/// Only validated, shared summaries can reach the roster. Raw matches are dropped
/// once their statistics have been calculated.
#[derive(Default)]
pub struct Profiles(HashMap<String, Vec<Career>>);

impl Profiles {
    pub fn from_records(records: impl IntoIterator<Item = (String, Profile)>) -> Self {
        Self(
            records
                .into_iter()
                .filter_map(|(name, profile)| {
                    let rows = profile.summaries();
                    (!rows.is_empty()).then_some((name, rows))
                })
                .collect(),
        )
    }

    pub(crate) fn for_player(&self, id: &str) -> &[Career] {
        self.0.get(id).map_or(&[], Vec::as_slice)
    }
}

impl Profile {
    fn summaries(self) -> Vec<Career> {
        match self {
            Self::History {
                opted_in: true,
                rank,
                peak,
                mut matches,
            } => {
                matches.retain(|m| m.rounds > 0);
                // Equal or missing timestamps keep the export's newest-first order.
                matches.sort_by_key(|m| Reverse(m.timestamp));
                Mode::QUEUES
                    .into_iter()
                    .chain([Mode::Legacy])
                    .filter_map(|mode| aggregate(&matches, mode, rank, peak))
                    .collect()
            }
            Self::Summary {
                opted_in: true,
                mut career,
            } if career.games > 0
                && career.win <= 100
                && career.hs <= 100
                && career.kd.is_finite()
                && career.kd >= 0.0 =>
            {
                // Without individual games we cannot verify a queue or sample size.
                career.mode = Mode::Legacy;
                vec![career]
            }
            _ => Vec::new(),
        }
    }
}

#[derive(Default)]
struct Totals {
    games: u16,
    wins: u64,
    kills: u64,
    deaths: u64,
    rounds: u64,
    score: u64,
    headshots: u64,
    hits: u64,
}

fn percent(part: u64, total: u64) -> u8 {
    ((part * 100 + total / 2) / total.max(1)) as u8
}

fn aggregate(matches: &[Game], mode: Mode, rank: Option<u8>, peak: Option<u8>) -> Option<Career> {
    let mut total = Totals::default();
    for m in matches
        .iter()
        .filter(|m| m.mode == mode || (mode == Mode::Legacy && m.mode == Mode::Unknown))
        .take(usize::from(HISTORY_LIMIT))
    {
        total.games += 1;
        total.wins += u64::from(m.won);
        total.kills += u64::from(m.kills);
        total.deaths += u64::from(m.deaths);
        total.rounds += u64::from(m.rounds);
        total.score += u64::from(m.score);
        total.headshots += u64::from(m.headshots);
        total.hits += u64::from(m.headshots) + u64::from(m.bodyshots) + u64::from(m.legshots);
    }
    if total.games == 0 {
        return None;
    }
    Some(Career {
        mode,
        rank,
        peak,
        games: total.games,
        win: percent(total.wins, u64::from(total.games)),
        kd: total.kills as f32 / total.deaths.max(1) as f32,
        acs: u16::try_from((total.score + total.rounds / 2) / total.rounds).ok()?,
        hs: percent(total.headshots, total.hits),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(matches: Vec<Game>) -> Vec<Career> {
        Profile::History {
            opted_in: true,
            rank: Some(21),
            peak: Some(24),
            matches,
        }
        .summaries()
    }

    #[test]
    fn career_totals_are_weighted_by_rounds_and_hits() {
        let rows = history(vec![
            Game {
                won: true,
                kills: 18,
                deaths: 10,
                rounds: 20,
                score: 5000,
                headshots: 20,
                bodyshots: 50,
                legshots: 10,
                ..Default::default()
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
        ]);
        let c = &rows[0];
        assert_eq!(
            (c.games, c.win, c.acs, c.hs, c.rank, c.peak),
            (2, 50, 200, 30, Some(21), Some(24))
        );
        assert!((c.kd - 1.2).abs() < 0.001);
        assert_eq!(c.mode, Mode::Legacy);
    }

    #[test]
    fn newest_twenty_per_queue() {
        let mut matches = vec![];
        for n in 1..=25 {
            matches.push(Game {
                mode: Mode::Competitive,
                timestamp: n.into(),
                won: n > 5,
                kills: n,
                deaths: 1,
                rounds: 1,
                ..Default::default()
            });
            if n > 18 {
                matches.push(Game {
                    mode: Mode::Swiftplay,
                    timestamp: n.into(),
                    kills: 4,
                    deaths: 2,
                    rounds: 2,
                    ..Default::default()
                });
            }
        }
        let rows = history(matches);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].mode, rows[0].games, rows[0].win, rows[0].kd),
            (Mode::Competitive, 20, 100, 15.5)
        );
        assert_eq!(
            (rows[1].mode, rows[1].games, rows[1].win, rows[1].kd),
            (Mode::Swiftplay, 7, 0, 2.0)
        );
    }

    #[test]
    fn zero_rounds_are_ignored_and_tied_games_keep_input_order() {
        let mut matches = vec![Game {
            timestamp: 100,
            kills: 300,
            ..Default::default()
        }];
        matches.extend((0..21).map(|i| Game {
            rounds: 1,
            kills: 1,
            won: i < 20,
            ..Default::default()
        }));
        let rows = history(matches);
        assert_eq!((rows[0].win, rows[0].kd, rows[0].hs), (100, 20.0, 0));
    }

    #[test]
    fn private_or_invalid_profiles_are_discarded() {
        for record in [
            Profile::History {
                opted_in: false,
                rank: Some(10),
                peak: None,
                matches: vec![Game {
                    rounds: 2,
                    ..Default::default()
                }],
            },
            Profile::Summary {
                opted_in: false,
                career: Career {
                    games: 10,
                    ..Default::default()
                },
            },
            Profile::Summary {
                opted_in: true,
                career: Career {
                    games: 10,
                    hs: 101,
                    ..Default::default()
                },
            },
        ] {
            assert!(record.summaries().is_empty());
        }
    }
}
