use super::scoreboard::build_entry;
use crate::{
    config::RiotConfig,
    dto::match_data::MatchDetailsResponse,
    error::{Result, RiotError},
    repositories::{MatchProvider, MatchRepository},
    storage::{CachedMatch, Catalog},
};
use rucon_core::{Mode, Outcome, summarize};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

struct Fixture(AtomicUsize);

impl MatchProvider for Fixture {
    fn fetch(&self, id: &str) -> Result<MatchDetailsResponse> {
        self.0.fetch_add(1, Ordering::Relaxed);
        if id == "busy" {
            return Err(RiotError::RateLimited(Duration::from_secs(10)));
        }
        Ok(serde_json::from_str(include_str!("../../../tests/fixtures/completed.json")).unwrap())
    }
}

#[test]
fn career_and_scoreboard_share_one_response_and_agree_on_totals() {
    let provider = Arc::new(Fixture(AtomicUsize::new(0)));
    let cfg = RiotConfig {
        detail_pace: Duration::ZERO,
        ..RiotConfig::default()
    };
    let repository = MatchRepository::new(provider.clone(), cfg);
    let completed = CachedMatch::from_details(&repository.get("m-1", 0).unwrap());
    let stats = summarize(&[completed.games["player-a"]]).unwrap();
    let entry = build_entry(
        &repository.get("m-1", 0).unwrap(),
        "player-a",
        &Catalog::default(),
    )
    .unwrap();
    assert_eq!(provider.0.load(Ordering::Relaxed), 1);
    assert_eq!((entry.mode, entry.outcome), (Mode::Swiftplay, Outcome::Win));
    assert_eq!(entry.team(true).next().unwrap().account_level, Some(357));
    assert_eq!(entry.team(false).next().unwrap().account_level, None);
    assert_eq!((entry.local_acs, entry.local_hs), (stats.acs, stats.hs));
    assert_eq!(
        (stats.kd, stats.win, stats.acs, stats.hs),
        (2.0, 100, 250, Some(30))
    );
    assert!(
        build_entry(
            &repository.get("m-1", 0).unwrap(),
            "different-account",
            &Catalog::default()
        )
        .is_none()
    );
}

#[test]
fn rate_limit_prevents_new_requests_but_keeps_cached_data_available() {
    let provider = Arc::new(Fixture(AtomicUsize::new(0)));
    let cfg = RiotConfig {
        detail_pace: Duration::ZERO,
        ..RiotConfig::default()
    };
    let repository = MatchRepository::new(provider.clone(), cfg);
    assert!(repository.get("m-1", 0).is_ok());
    assert!(matches!(
        repository.get("busy", 0),
        Err(RiotError::RateLimited(_))
    ));
    assert!(matches!(
        repository.get("other", 0),
        Err(RiotError::RateLimited(_))
    ));
    assert!(repository.get("m-1", 0).is_ok());
    assert_eq!(provider.0.load(Ordering::Relaxed), 2);
}
