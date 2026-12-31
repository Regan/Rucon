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
        if before_ascendant && tier > 24 {
            return None;
        }
        let adjusted = if before_ascendant && tier >= 21 {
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
    pub const fn label(self) -> &'static str {
        match self.0 {
            3 => "Iron 1",
            4 => "Iron 2",
            5 => "Iron 3",
            6 => "Bronze 1",
            7 => "Bronze 2",
            8 => "Bronze 3",
            9 => "Silver 1",
            10 => "Silver 2",
            11 => "Silver 3",
            12 => "Gold 1",
            13 => "Gold 2",
            14 => "Gold 3",
            15 => "Platinum 1",
            16 => "Platinum 2",
            17 => "Platinum 3",
            18 => "Diamond 1",
            19 => "Diamond 2",
            20 => "Diamond 3",
            21 => "Ascendant 1",
            22 => "Ascendant 2",
            23 => "Ascendant 3",
            24 => "Immortal 1",
            25 => "Immortal 2",
            26 => "Immortal 3",
            27 => "Radiant",
            _ => "Unrated",
        }
    }
}

impl fmt::Display for RankTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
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
        assert_eq!(RankTier::from_ranked(25, true), None);
        assert_eq!(RankTier::from_ranked(27, true), None);
        assert_eq!(RankTier::UNRATED.division(), RankDivision::Unrated);
        assert_eq!(
            RankTier::from_tier(3).unwrap().division(),
            RankDivision::Iron
        );
        assert_eq!(
            RankTier::from_tier(21).unwrap().division(),
            RankDivision::Ascendant
        );
        assert_eq!(
            RankTier::from_tier(26).unwrap().division(),
            RankDivision::Immortal
        );
        assert_eq!(
            RankTier::from_tier(27).unwrap().division(),
            RankDivision::Radiant
        );
    }
}
