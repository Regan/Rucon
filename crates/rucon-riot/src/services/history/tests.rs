use super::{fill_rr_changes, scoreboard::build_entry};
use crate::{
    config::RiotConfig,
    dto::match_data::MatchDetailsResponse,
    error::{Result, RiotError},
    repositories::{MatchProvider, MatchRepository},
    storage::{CachedMatch, Catalog},
};
use rucon_core::{HistoryEntry, Mode, Outcome, summarize};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

struct Fixture(AtomicUsize);

fn history_card(id: &str, mode: Mode) -> Arc<HistoryEntry> {
    Arc::new(HistoryEntry {
        match_id: id.into(),
        mode,
        local_rr: Some(52),
        ..Default::default()
    })
}

#[test]
fn rr_changes_match_ids_across_promotions_and_distinguish_zero_from_unknown() {
    let mut cards =
        ["win", "loss", "draw", "missing", "absent"].map(|id| history_card(id, Mode::Competitive));
    let updates = serde_json::from_str(r#"{
        "Subject":"me", "Matches":[
            {"MatchID":"draw","RankedRatingEarned":0},
            {"MatchID":"loss","RankedRatingEarned":-14},
            {"MatchID":"missing"},
            {"MatchID":"win","RankedRatingBeforeUpdate":92,"RankedRatingAfterUpdate":12,"RankedRatingEarned":20}
        ]
    }"#).unwrap();
    assert!(fill_rr_changes(&mut cards, "me", || Ok(updates)));
    assert_eq!(
        cards.each_ref().map(|e| e.local_rr_change),
        [Some(20), Some(-14), Some(0), None, None]
    );
    assert!(cards.iter().all(|e| e.local_rr == Some(52)));
}

#[test]
fn rr_lookup_skips_cached_and_unranked_matches_and_tolerates_unavailable_data() {
    let mut cards = [
        history_card("cached", Mode::Competitive),
        history_card("casual", Mode::Swiftplay),
        history_card("new", Mode::Competitive),
    ];
    Arc::make_mut(&mut cards[0]).local_rr_change = Some(-12);
    assert!(!fill_rr_changes(&mut cards[..2], "me", || panic!(
        "unnecessary lookup"
    )));
    let original = cards.clone();
    assert!(!fill_rr_changes(&mut cards, "me", || Err(
        RiotError::NotFound
    )));
    let other = serde_json::from_str(
        r#"{"Subject":"other","Matches":[{"MatchID":"new","RankedRatingEarned":10}]}"#,
    )
    .unwrap();
    assert!(!fill_rr_changes(&mut cards, "me", || Ok(other)));
    assert_eq!(cards, original);
}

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
