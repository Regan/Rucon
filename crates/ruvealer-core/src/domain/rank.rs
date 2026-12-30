use std::fmt;

/// Broad competitive division for styling and grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RankDivision {
    Unrated,
    Iron,
    Bronze,
    Silver,
    Gold,
    Platinum,
    Diamond,
    Ascendant,
    Immortal,
    Radiant,
}

/// Validated VALORANT competitive tier (`0` for Unrated, `3..=27` for Iron 1 .. Radiant).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RankTier(u8);

impl RankTier {
    pub const UNRATED: Self = Self(0);

    /// Parses a modern competitive tier ID (`0` or `3..=27`).
    #[must_use]
    pub const fn from_tier(tier: u8) -> Option<Self> {
        match tier {
            0 | 3..=27 => Some(Self(tier)),
            _ => None,
        }
    }

    /// Parses a ranked tier (`3..=27`), remapping pre-Ascendant Immortal/Radiant tiers (21..=24).
    #[must_use]
    pub const fn from_ranked(tier: u8, before_ascendant: bool) -> Option<Self> {
        let adjusted = if before_ascendant && tier >= 21 && tier <= 24 {
            tier + 3
        } else {
            tier
        };
        if adjusted >= 3 && adjusted <= 27 {
            Some(Self(adjusted))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_ranked(self) -> bool {
        self.0 >= 3 && self.0 <= 27
    }

    #[must_use]
    pub const fn division(self) -> RankDivision {
        if !self.is_ranked() {
            return RankDivision::Unrated;
        }
        match self.0 / 3 {
            1 => RankDivision::Iron,
            2 => RankDivision::Bronze,
            3 => RankDivision::Silver,
            4 => RankDivision::Gold,
            5 => RankDivision::Platinum,
            6 => RankDivision::Diamond,
            7 => RankDivision::Ascendant,
            8 => RankDivision::Immortal,
            _ => RankDivision::Radiant,
        }
    }

    /// Human-readable rank label (e.g. `"Unrated"`, `"Diamond 2"`, `"Radiant"`).
    #[must_use]
    pub fn label(self) -> String {
        let base = match self.division() {
            RankDivision::Unrated => return "Unrated".into(),
            RankDivision::Iron => "Iron",
            RankDivision::Bronze => "Bronze",
            RankDivision::Silver => "Silver",
            RankDivision::Gold => "Gold",
            RankDivision::Platinum => "Platinum",
            RankDivision::Diamond => "Diamond",
            RankDivision::Ascendant => "Ascendant",
            RankDivision::Immortal => "Immortal",
            RankDivision::Radiant => return "Radiant".into(),
        };
        format!("{base} {}", self.0 % 3 + 1)
    }
}

impl fmt::Display for RankTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_tiers_and_labels_are_normalized() {
        assert_eq!(RankTier::from_ranked(24, true), Some(RankTier(27)));
        assert_eq!(RankTier::from_ranked(21, true), Some(RankTier(24)));
        assert_eq!(RankTier::from_ranked(21, false), Some(RankTier(21)));
        assert_eq!(RankTier::from_ranked(2, false), None);
        assert_eq!(RankTier::from_ranked(0, true), None);

        assert_eq!(RankTier::UNRATED.label(), "Unrated");
        assert_eq!(RankTier::from_tier(19).unwrap().label(), "Diamond 2");
        assert_eq!(RankTier::from_tier(27).unwrap().label(), "Radiant");
        assert_eq!(RankTier::from_tier(2), None);
    }
}
