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
    let repository = MatchRepository::new(
        provider.clone(),
        cfg,
        crate::transport::CancelToken::default(),
    );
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
    let repository = MatchRepository::new(
        provider.clone(),
        cfg,
        crate::transport::CancelToken::default(),
    );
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

#[derive(Default)]
struct FakeHistoryApi {
    ids: std::sync::Mutex<Vec<&'static str>>,
    fail_detail: std::sync::Mutex<Option<&'static str>>,
    current_rr: AtomicUsize,
    content_calls: AtomicUsize,
    content_gate: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    history_calls: AtomicUsize,
    detail_calls: AtomicUsize,
    mmr_calls: AtomicUsize,
    fail_history: std::sync::atomic::AtomicBool,
}

impl crate::transport::RiotApi for FakeHistoryApi {
    fn puuid(&self) -> &str {
        "me"
    }
    fn region(&self) -> &str {
        "na"
    }
    fn local_port(&self) -> u16 {
        0
    }
    fn local_basic_auth(&self) -> &str {
        ""
    }
    fn set_version(&self, _: &str) {}
    fn set_fallback_version(&self, _: &str) {}
    fn game_running(&self) -> Result<bool> {
        Ok(true)
    }
    fn presences(&self) -> Result<crate::dto::presence::PresenceList> {
        Ok(crate::dto::presence::PresenceList::default())
    }
    fn pregame_match_id(&self, _: &str) -> Result<crate::dto::live::MatchRef> {
        Err(RiotError::NotFound)
    }
    fn pregame_match(&self, _: &str) -> Result<crate::dto::live::PregameMatch> {
        Err(RiotError::NotFound)
    }
    fn core_match_id(&self, _: &str) -> Result<crate::dto::live::MatchRef> {
        Err(RiotError::NotFound)
    }
    fn core_match(&self, _: &str) -> Result<crate::dto::live::CoreGameMatch> {
        Err(RiotError::NotFound)
    }
    fn party(&self, _: &str) -> Result<crate::dto::live::Party> {
        Err(RiotError::NotFound)
    }
    fn resolve_names(&self, puuids: &[String]) -> Result<Vec<crate::dto::match_data::NameEntry>> {
        Ok(puuids
            .iter()
            .map(|id| crate::dto::match_data::NameEntry {
                subject: id.clone(),
                game_name: format!("Player-{id}"),
                tag_line: "001".into(),
            })
            .collect())
    }
    fn mmr(&self, _: &str) -> Result<crate::dto::mmr::MmrResponse> {
        self.mmr_calls.fetch_add(1, Ordering::SeqCst);
        Ok(serde_json::from_str(
            &r#"{"QueueSkills":{"competitive":{"SeasonalInfoBySeasonID":{"act-1":{"SeasonID":"act-1","NumberOfGames":10,"NumberOfWins":6,"CompetitiveTier":18,"RankedRating":45}}}}}"#.replace(":45", &format!(":{}", self.current_rr.load(Ordering::SeqCst))),
        )
        .unwrap())
    }
    fn content(&self) -> Result<crate::dto::mmr::ContentResponse> {
        self.content_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(rx) = self.content_gate.lock().unwrap().take() {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        Ok(serde_json::from_str(
            r#"{"Seasons":[{"ID":"act-1","Name":"Act 1","Type":"act","IsActive":true}]}"#,
        )
        .unwrap())
    }
    fn match_history(
        &self,
        _: &str,
        _: usize,
        _: Option<&str>,
    ) -> Result<crate::dto::match_data::MatchHistoryResponse> {
        self.history_calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_history.load(Ordering::SeqCst) {
            return Err(RiotError::Http("transient".into()));
        }
        let history = self
            .ids
            .lock()
            .unwrap()
            .iter()
            .map(|id| serde_json::json!({"MatchID":id,"QueueID":"competitive"}))
            .collect::<Vec<_>>();
        Ok(serde_json::from_value(serde_json::json!({"Subject":"me","History":history})).unwrap())
    }
    fn match_details(&self, id: &str) -> Result<MatchDetailsResponse> {
        self.detail_calls.fetch_add(1, Ordering::SeqCst);
        if *self.fail_detail.lock().unwrap() == Some(id) {
            return Err(RiotError::Http("transient detail".into()));
        }
        let mut details: MatchDetailsResponse = serde_json::from_str(
            r#"{
                "matchInfo": { "matchId": "h-1", "mapId": "/Game/Maps/Ascent/Ascent", "gameStartMillis": 1700000000000, "queueID": "competitive" },
                "players": [
                    { "subject": "me", "gameName": "Me", "tagLine": "001", "teamId": "Blue", "competitiveTier": 18, "stats": { "score": 4000, "roundsPlayed": 20, "kills": 18, "deaths": 12, "assists": 4 } },
                    { "subject": "other", "teamId": "Red", "competitiveTier": 99, "stats": { "score": 3000, "roundsPlayed": 20, "kills": 10, "deaths": 15, "assists": 2 } }
                ],
                "teams": [{ "teamId": "Blue", "won": true, "roundsWon": 13 }, { "teamId": "Red", "won": false, "roundsWon": 7 }]
            }"#,
        )
        .unwrap();
        details.match_info.match_id = id.into();
        Ok(details)
    }
    fn competitive_updates(
        &self,
        _: &str,
        _: usize,
    ) -> Result<crate::dto::mmr::CompetitiveUpdates> {
        Ok(serde_json::from_str(
            r#"{"Subject":"me","Matches":[{"MatchID":"h-1","RankedRatingEarned":21}]}"#,
        )
        .unwrap())
    }
    fn catalog_agents(&self) -> Option<std::collections::HashMap<String, String>> {
        None
    }
    fn catalog_maps(&self) -> Option<std::collections::HashMap<String, String>> {
        None
    }
    fn catalog_version(&self) -> String {
        String::new()
    }
}

#[test]
fn match_history_service_loads_caches_survives_errors_and_hydrates_ranks() {
    use super::{HistoryDependencies, MatchHistoryService};
    use crate::{
        services::{careers::CareerService, names::NameDirectory, ranks::RankDirectory},
        storage::{HistoryCacheStorage, MatchCacheStorage},
        transport::ApiMatchProvider,
    };
    use rucon_core::{HistoryState, RankTier};
    use std::sync::{RwLock, mpsc::channel};
    use std::time::Instant;

    let dir = std::env::temp_dir().join(format!("rucon-history-svc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let cfg = RiotConfig {
        detail_pace: Duration::ZERO,
        career_workers: 2,
        detail_backoff: Duration::ZERO,
        career_fresh: Duration::ZERO,
        ..RiotConfig::default()
    };
    let api = Arc::new(FakeHistoryApi {
        ids: std::sync::Mutex::new(vec!["h-1"]),
        current_rr: AtomicUsize::new(45),
        ..Default::default()
    });
    let client: Arc<dyn crate::transport::RiotApi> = api.clone();
    let cancel = crate::transport::CancelToken::default();
    let names = Arc::new(NameDirectory::new(cfg, cancel.clone()));
    let ranks = Arc::new(RankDirectory::new(cfg, cancel.clone()));
    let catalog = Arc::new(RwLock::new(Arc::new(Catalog::default())));
    let matches = Arc::new(MatchRepository::new(
        Arc::new(ApiMatchProvider(client.clone())),
        cfg,
        cancel.clone(),
    ));
    let (wake_tx, wake_rx) = channel();
    let careers = CareerService::new(
        &client,
        ranks.clone(),
        MatchCacheStorage::new(dir.join("matches.json"), 10),
        cfg,
        cancel.clone(),
        &wake_tx,
        &matches,
    );
    let history_path = dir.join("history.json");
    let svc = MatchHistoryService::new(
        HistoryDependencies {
            pool: careers.background(),
            client,
            names,
            ranks,
            catalog,
            matches,
        },
        HistoryCacheStorage::new(history_path.clone(), 10),
        cfg,
        cancel,
        wake_tx,
    );

    let wait_ready = |svc: &MatchHistoryService| {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let st = svc.state();
            if matches!(&*st, HistoryState::Ready(list) if !list.is_empty()) {
                return st;
            }
            assert!(Instant::now() < deadline, "timed out waiting for Ready");
            let _ = wake_rx.recv_timeout(Duration::from_millis(20));
        }
    };

    // 1. Cold load populates name, RR change, and writes history.json.
    svc.request();
    let ready = wait_ready(&svc);
    let entry = ready.find("h-1").unwrap();
    assert_eq!(entry.local_rr_change, Some(21));
    assert_eq!(entry.local_rr, Some(45));
    assert_eq!(
        entry
            .players
            .iter()
            .find(|p| p.puuid == "other")
            .unwrap()
            .riot_id
            .as_ref()
            .map(rucon_core::RiotId::name),
        Some("Player-other")
    );
    assert_eq!(api.detail_calls.load(Ordering::SeqCst), 1);
    let save_deadline = Instant::now() + Duration::from_secs(2);
    while !history_path.is_file() && Instant::now() < save_deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(history_path.is_file());

    // 2. Successful refresh hits cache with zero extra match_details calls.
    api.current_rr.store(66, Ordering::SeqCst);
    svc.request();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if api.history_calls.load(Ordering::SeqCst) >= 2 && !svc.state().is_loading() {
            break;
        }
        assert!(Instant::now() < deadline);
        let _ = wake_rx.recv_timeout(Duration::from_millis(20));
    }
    assert!(svc.state().find("h-1").is_some());
    assert_eq!(api.detail_calls.load(Ordering::SeqCst), 1);

    // 3. Transient list error preserves already-loaded entries.
    assert_eq!(svc.state().find("h-1").unwrap().local_rr, Some(66));
    assert_eq!(api.mmr_calls.load(Ordering::SeqCst), 2);
    api.fail_history.store(true, Ordering::SeqCst);
    svc.request();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if api.history_calls.load(Ordering::SeqCst) >= 3 && !svc.state().is_loading() {
            break;
        }
        assert!(Instant::now() < deadline);
        let _ = wake_rx.recv_timeout(Duration::from_millis(20));
    }
    assert!(svc.state().find("h-1").is_some());
    assert_eq!(api.detail_calls.load(Ordering::SeqCst), 1);

    // 4. On-demand scoreboard rank hydration updates `other` and wakes Roster + History.
    svc.request_match_ranks("h-1".into());
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_roster_wake = false;
    loop {
        while let Ok(w) = wake_rx.try_recv() {
            if w == crate::Wake::Roster {
                saw_roster_wake = true;
            }
        }
        let st = svc.state();
        let other = st
            .find("h-1")
            .unwrap()
            .players
            .iter()
            .find(|p| p.puuid == "other")
            .unwrap();
        if other.rank == RankTier::from_tier(18) && saw_roster_wake {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for rank hydration"
        );
        std::thread::sleep(Duration::from_millis(15));
    }

    api.fail_history.store(false, Ordering::SeqCst);
    let refresh = |ids: Vec<&'static str>, failure| {
        *api.ids.lock().unwrap() = ids;
        *api.fail_detail.lock().unwrap() = failure;
        let before = api.history_calls.load(Ordering::SeqCst);
        let previous = svc.state();
        svc.request();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let state = svc.state();
            if api.history_calls.load(Ordering::SeqCst) > before
                && !state.is_loading()
                && !Arc::ptr_eq(&previous, &state)
            {
                return state;
            }
            assert!(Instant::now() < deadline);
            let _ = wake_rx.recv_timeout(Duration::from_millis(10));
        }
    };
    for (ids, missing, visible) in [
        (vec!["new", "h-1"], "new", vec!["h-1"]),
        (vec!["new", "mid", "h-1"], "mid", vec!["new", "h-1"]),
        (
            vec!["new", "mid", "h-1", "old"],
            "old",
            vec!["new", "mid", "h-1"],
        ),
    ] {
        let partial = refresh(ids.clone(), Some(missing));
        assert!(matches!(&*partial, HistoryState::Partial(_)));
        assert_eq!(
            partial
                .entries()
                .iter()
                .map(|e| e.match_id.as_str())
                .collect::<Vec<_>>(),
            visible
        );
        let recovered = refresh(ids.clone(), None);
        assert!(matches!(&*recovered, HistoryState::Ready(_)));
        assert_eq!(
            recovered
                .entries()
                .iter()
                .map(|e| e.match_id.as_str())
                .collect::<Vec<_>>(),
            ids
        );
    }
    assert!(matches!(&*refresh(vec![], None), HistoryState::Ready(v) if v.is_empty()));
    let cold = refresh(vec!["bad"], Some("bad"));
    assert!(matches!(&*cold, HistoryState::Error(_)));
    for (ids, bad) in [
        (vec!["x", "bad-mid", "y"], "bad-mid"),
        (vec!["a", "b", "bad-end"], "bad-end"),
    ] {
        let cold = refresh(ids.clone(), Some(bad));
        assert!(matches!(&*cold, HistoryState::Partial(_)));
        assert_eq!(
            cold.entries()
                .iter()
                .map(|e| e.match_id.as_str())
                .collect::<Vec<_>>(),
            ids.into_iter().filter(|id| *id != bad).collect::<Vec<_>>()
        );
    }
    drop(svc);
    drop(careers);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn delayed_seasons_do_not_block_five_live_histories() {
    use crate::{
        services::{careers::CareerService, ranks::RankDirectory},
        storage::MatchCacheStorage,
        transport::{ApiMatchProvider, CancelToken},
    };
    let cfg = RiotConfig::default();
    let (release, wait) = std::sync::mpsc::channel();
    let api = Arc::new(FakeHistoryApi {
        content_gate: std::sync::Mutex::new(Some(wait)),
        ..Default::default()
    });
    let client: Arc<dyn crate::transport::RiotApi> = api.clone();
    let cancel = CancelToken::default();
    let ranks = Arc::new(RankDirectory::new(cfg, cancel.clone()));
    let repository = Arc::new(MatchRepository::new(
        Arc::new(ApiMatchProvider(client.clone())),
        cfg,
        cancel.clone(),
    ));
    let (wake, rx) = std::sync::mpsc::channel();
    let careers = CareerService::new(
        &client,
        ranks,
        MatchCacheStorage::new(Default::default(), 10),
        cfg,
        cancel,
        &wake,
        &repository,
    );
    for id in ["me", "two", "three", "four", "five"] {
        careers.schedule(&Arc::from(id), Mode::Competitive, "match");
    }
    let wait_for = |calls: &AtomicUsize| {
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while calls.load(Ordering::SeqCst) < 5 && std::time::Instant::now() < until {
            let _ = rx.recv_timeout(Duration::from_millis(10));
        }
        calls.load(Ordering::SeqCst)
    };
    let lists = wait_for(&api.history_calls);
    release.send(()).unwrap();
    assert_eq!(lists, 5);
    assert_eq!(wait_for(&api.mmr_calls), 5);
    assert_eq!(api.content_calls.load(Ordering::SeqCst), 1);
}
