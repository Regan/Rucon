//! Domain entities, value objects, and pure game-domain algorithms.

pub mod history;
pub mod match_state;
pub mod party;
pub mod rank;
pub mod riot_id;
pub mod stats;

pub use history::{HistoryEntry, HistoryState, Outcome, ScoreboardPlayer};
pub use match_state::{Match, Mode, Phase, Player, Stats};
pub use party::assign_parties;
pub use rank::{RankDivision, RankTier};
pub use riot_id::RiotId;
pub use stats::{Career, CompletedGame, HISTORY_LIMIT, per_round, percent, summarize};
