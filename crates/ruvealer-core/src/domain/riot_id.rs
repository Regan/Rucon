use std::fmt::{self, Write as _};

/// Validated Riot ID (`GameName#TagLine`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RiotId {
    name: String,
    tag: String,
}

impl RiotId {
    /// Constructs a validated `RiotId` from separate name and tag parts.
    #[must_use]
    pub fn new(name: &str, tag: &str) -> Option<Self> {
        let name = name.trim();
        let tag = tag.trim();
        if name.is_empty() || tag.is_empty() {
            return None;
        }
        Some(Self {
            name: name.to_owned(),
            tag: tag.to_owned(),
        })
    }

    /// Parses a combined `"Name#Tag"` string.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let (name, tag) = raw.rsplit_once('#')?;
        Self::new(name, tag)
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn tag(&self) -> &str {
        &self.tag
    }

    /// Tracker.gg profile overview URL for this Riot ID.
    #[must_use]
    pub fn tracker_url(&self) -> String {
        format!(
            "https://tracker.gg/valorant/profile/riot/{}%23{}/overview",
            percent_encode(&self.name),
            percent_encode(&self.tag)
        )
    }
}

impl fmt::Display for RiotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.name, self.tag)
    }
}

pub(super) fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_encodes_tracker_urls() {
        let id = RiotId::parse("Ace Of #EU1").unwrap();
        assert_eq!(id.name(), "Ace Of");
        assert_eq!(id.tag(), "EU1");
        assert_eq!(
            id.tracker_url(),
            "https://tracker.gg/valorant/profile/riot/Ace%20Of%23EU1/overview"
        );

        let unicode = RiotId::parse("Ünï#ab").unwrap();
        assert!(unicode.tracker_url().contains("%C3%9Cn%C3%AF%23ab"));

        assert!(RiotId::parse("NoTag").is_none());
        assert!(RiotId::parse("#onlytag").is_none());
        assert!(RiotId::parse("onlyname#").is_none());
    }
}
