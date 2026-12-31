use super::*;
use crate::{
    dto::{
        live::{CoreGameMatch, MatchRef, Party, PregameMatch},
        match_data::{MatchDetailsResponse, MatchHistoryResponse, NameEntry},
        mmr::{CompetitiveUpdates, ContentResponse, MmrResponse},
        presence::PresenceList,
    },
    transport::RiotApi,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rucon_core::{Mode, RiotId};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    sync::mpsc::channel,
};

struct FakeState {
    game_running: bool,
    presences_json: String,
    pregame_id: Option<String>,
    pregame_json: Option<String>,
    core_id: Option<String>,
    core_json: Option<String>,
    party_json: Option<String>,
    names: Vec<(String, String, String)>,
}

struct FakeRiotApi {
    state: std::sync::Mutex<FakeState>,
    core_fetches: AtomicUsize,
    id_fetches: AtomicUsize,
    name_fetches: AtomicUsize,
    party_fetches: AtomicUsize,
    scripted_history: AtomicBool,
    list_fetches: AtomicUsize,
    first_fetches: AtomicUsize,
    retry_fetches: AtomicUsize,
    catalog_gate: std::sync::Mutex<Option<Receiver<()>>>,
}

impl FakeRiotApi {
    fn new(state: FakeState) -> Arc<Self> {
        Arc::new(Self {
            state: std::sync::Mutex::new(state),
            core_fetches: AtomicUsize::new(0),
            id_fetches: AtomicUsize::new(0),
            name_fetches: AtomicUsize::new(0),
            party_fetches: AtomicUsize::new(0),
            scripted_history: AtomicBool::new(false),
            list_fetches: AtomicUsize::new(0),
            first_fetches: AtomicUsize::new(0),
            retry_fetches: AtomicUsize::new(0),
            catalog_gate: Default::default(),
        })
    }
}

impl RiotApi for FakeRiotApi {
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
        Ok(self.state.lock().unwrap().game_running)
    }
    fn presences(&self) -> Result<PresenceList> {
        let json = self.state.lock().unwrap().presences_json.clone();
        Ok(serde_json::from_str(&json).unwrap())
    }
    fn pregame_match_id(&self, _: &str) -> Result<MatchRef> {
        let id = self
            .state
            .lock()
            .unwrap()
            .pregame_id
            .clone()
            .ok_or(RiotError::NotFound)?;
        Ok(serde_json::from_str(&format!(r#"{{"MatchID":"{id}"}}"#)).unwrap())
    }
    fn pregame_match(&self, _: &str) -> Result<PregameMatch> {
        let json = self
            .state
            .lock()
            .unwrap()
            .pregame_json
            .clone()
            .ok_or(RiotError::NotFound)?;
        Ok(serde_json::from_str(&json).unwrap())
    }
    fn core_match_id(&self, _: &str) -> Result<MatchRef> {
        self.id_fetches.fetch_add(1, Ordering::SeqCst);
        let id = self
            .state
            .lock()
            .unwrap()
            .core_id
            .clone()
            .ok_or(RiotError::NotFound)?;
        Ok(serde_json::from_str(&format!(r#"{{"MatchID":"{id}"}}"#)).unwrap())
    }
    fn core_match(&self, _: &str) -> Result<CoreGameMatch> {
        self.core_fetches.fetch_add(1, Ordering::SeqCst);
        let json = self
            .state
            .lock()
            .unwrap()
            .core_json
            .clone()
            .ok_or(RiotError::NotFound)?;
        Ok(serde_json::from_str(&json).unwrap())
    }
    fn party(&self, _: &str) -> Result<Party> {
        self.party_fetches.fetch_add(1, Ordering::SeqCst);
        let json = self
            .state
            .lock()
            .unwrap()
            .party_json
            .clone()
            .ok_or(RiotError::NotFound)?;
        Ok(serde_json::from_str(&json).unwrap())
    }
    fn resolve_names(&self, puuids: &[String]) -> Result<Vec<NameEntry>> {
        self.name_fetches.fetch_add(1, Ordering::SeqCst);
        let names = self.state.lock().unwrap().names.clone();
        Ok(names
            .into_iter()
            .filter(|(id, _, _)| puuids.contains(id))
            .map(|(subject, game_name, tag_line)| NameEntry {
                subject,
                game_name,
                tag_line,
            })
            .collect())
    }
    fn mmr(&self, _: &str) -> Result<MmrResponse> {
        Err(RiotError::NotFound)
    }
    fn content(&self) -> Result<ContentResponse> {
        Ok(ContentResponse { seasons: vec![] })
    }
    fn match_history(
        &self,
        id: &str,
        limit: usize,
        queue: Option<&str>,
    ) -> Result<MatchHistoryResponse> {
        if id == "me" && self.scripted_history.load(Ordering::SeqCst) {
            assert_eq!(limit, rucon_core::HISTORY_LIMIT);
            assert_eq!(queue, Some("competitive"));
            self.list_fetches.fetch_add(1, Ordering::SeqCst);
            return Ok(serde_json::from_str(r#"{"Subject":"me","History":[{"MatchID":"first","QueueID":"competitive"},{"MatchID":"retry","QueueID":"competitive"}]}"#).unwrap());
        }
        Ok(serde_json::from_str(r#"{"History":[]}"#).unwrap())
    }
    fn match_details(&self, id: &str) -> Result<MatchDetailsResponse> {
        match id {
            "first" => {
                self.first_fetches.fetch_add(1, Ordering::SeqCst);
            }
            "retry" => {
                if self.retry_fetches.fetch_add(1, Ordering::SeqCst) == 0 {
                    return Err(RiotError::Http("interrupted".into()));
                }
            }
            _ => return Err(RiotError::NotFound),
        }
        Ok(serde_json::from_value(serde_json::json!({
            "matchInfo":{"matchId":id,"queueID":"competitive"},
            "players":[{"subject":"me","teamId":"Blue","stats":{"roundsPlayed":12,"kills":7,"deaths":4,"score":2200,"assists":2}}],
            "teams":[{"teamId":"Blue","won":true,"roundsWon":12}]
        })).unwrap())
    }
    fn competitive_updates(&self, _: &str, _: usize) -> Result<CompetitiveUpdates> {
        Err(RiotError::NotFound)
    }
    fn catalog_agents(&self) -> Option<HashMap<String, String>> {
        if let Some(rx) = self.catalog_gate.lock().unwrap().take() {
            rx.recv_timeout(Duration::from_secs(4)).unwrap();
        }
        Some(HashMap::from([("jett-id".into(), "Jett".into())]))
    }
    fn catalog_maps(&self) -> Option<HashMap<String, String>> {
        Some(HashMap::from([(
            "/game/maps/ascent/ascent".into(),
            "Ascent".into(),
        )]))
    }
    fn catalog_version(&self) -> String {
        "test-version".into()
    }
}

fn presence_json(loop_state: &str, map: &str, queue: &str, party: &str, score: [u16; 2]) -> String {
    let private = serde_json::json!({
        "sessionLoopState": loop_state,
        "matchPresenceData": {
            "sessionLoopState": loop_state,
            "matchMap": map,
            "queueId": queue,
        },
        "partyId": party,
        "partyOwnerMatchScoreAllyTeam": score[0],
        "partyOwnerMatchScoreEnemyTeam": score[1],
    });
    let encoded = STANDARD.encode(private.to_string());
    serde_json::json!({
        "presences": [{
            "puuid": "me",
            "product": "valorant",
            "private": encoded,
        }]
    })
    .to_string()
}

fn pregame_json(incognito: bool) -> String {
    serde_json::json!({
        "MapID": "/Game/Maps/Ascent/Ascent",
        "QueueID": "competitive",
        "AllyTeam": {
            "Players": [
                {
                    "Subject": "me",
                    "CharacterID": "jett-id",
                    "CharacterSelectionState": "locked",
                    "CompetitiveTier": 18,
                    "PlayerIdentity": { "Incognito": false, "AccountLevel": 100 }
                },
                {
                    "Subject": "ally-1",
                    "CharacterID": "jett-id",
                    "CharacterSelectionState": "",
                    "CompetitiveTier": 19,
                    "PlayerIdentity": { "Incognito": incognito, "AccountLevel": 50 }
                },
                {
                    "Subject": "duo",
                    "CharacterID": "jett-id",
                    "CharacterSelectionState": "locked",
                    "CompetitiveTier": 17,
                    "PlayerIdentity": { "Incognito": true, "AccountLevel": 75 }
                }
            ]
        }
    })
    .to_string()
}

fn core_json(map: &str) -> String {
    serde_json::json!({
        "MapID": map,
        "MatchmakingData": { "QueueID": "competitive" },
        "Players": [
            {
                "Subject": "me",
                "TeamID": "Blue",
                "CharacterID": "jett-id",
                "IsCoach": false,
                "PlayerIdentity": { "Incognito": false, "AccountLevel": 100 }
            },
            {
                "Subject": "enemy-1",
                "TeamID": "Red",
                "CharacterID": "jett-id",
                "IsCoach": false,
                "PlayerIdentity": { "Incognito": false, "AccountLevel": 200 }
            }
        ]
    })
    .to_string()
}

fn temp_paths(tag: &str) -> (std::path::PathBuf, AppPaths) {
    let dir = std::env::temp_dir().join(format!("rucon-session-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let paths = AppPaths::under(&dir);
    (dir, paths)
}

fn wait_until(
    session: &mut LiveSession,
    wake_rx: &std::sync::mpsc::Receiver<crate::Wake>,
    pred: impl Fn(&Match) -> bool,
) -> Match {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        session.next_fetch = Instant::now();
        if let Some(m) = session.tick(true).unwrap()
            && pred(&m)
        {
            return m;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for session state"
        );
        let _ = wake_rx.recv_timeout(Duration::from_millis(25));
    }
}

#[test]
fn live_session_transitions_pregame_incognito_core_cache_menus_and_game_closed() {
    let (dir, paths) = temp_paths("lifecycle");
    let cfg = RiotConfig {
        name_retry_wait: Duration::from_millis(20),
        detail_pace: Duration::ZERO,
        ..RiotConfig::default()
    };
    let api = FakeRiotApi::new(FakeState {
        game_running: true,
        presences_json: presence_json("MENUS", "", "", "", [0, 0]),
        pregame_id: Some("pre-1".into()),
        pregame_json: Some(pregame_json(true)),
        core_id: Some("core-1".into()),
        core_json: Some(core_json("/Game/Maps/Ascent/Ascent")),
        party_json: Some(
            r#"{"ID":"party-1","Members":[{"Subject":"me"},{"Subject":"duo"}]}"#.into(),
        ),
        names: vec![
            ("me".into(), "Me".into(), "001".into()),
            ("ally-1".into(), "Ally".into(), "002".into()),
            ("duo".into(), "Duo".into(), "003".into()),
            ("enemy-1".into(), "Foe".into(), "004".into()),
        ],
    });
    let (wake_tx, wake_rx) = channel();
    let mut session = LiveSession::new(api.clone(), paths, cfg, wake_tx);

    // 1. MENUS -> Waiting, empty roster.
    let menus = session.tick(true).unwrap().unwrap();
    assert_eq!(menus.phase, Phase::Waiting);
    assert!(menus.players.is_empty());

    // 2. PREGAME -> party resolves (revealing incognito duo), non-party incognito stays hidden.
    api.state.lock().unwrap().presences_json = presence_json(
        "PREGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "party-1",
        [0, 0],
    );
    let select = wait_until(&mut session, &wake_rx, |m| {
        m.phase == Phase::Select
            && m.players
                .iter()
                .any(|p| p.puuid == "duo" && p.riot_id == RiotId::parse("Duo#003"))
            && m.players
                .iter()
                .any(|p| p.puuid == "me" && p.riot_id == RiotId::parse("Me#001"))
    });
    let ally = select.players.iter().find(|p| p.puuid == "ally-1").unwrap();
    assert!(ally.hidden);
    assert_eq!(ally.riot_id, None);
    assert!(api.party_fetches.load(Ordering::SeqCst) >= 1);
    for (party, hidden) in [
        (r#"{"ID":"party-1","Members":[{"Subject":"me"}]}"#, true),
        (r#"{"ID":"party-1","Members":[{"Subject":"duo"}]}"#, true),
        (
            r#"{"ID":"other","Members":[{"Subject":"me"},{"Subject":"duo"}]}"#,
            true,
        ),
        (
            r#"{"ID":"party-1","Members":[{"Subject":"me"},{"Subject":"duo"}]}"#,
            false,
        ),
    ] {
        api.state.lock().unwrap().party_json = Some(party.into());
        session.party_refresh_at = Instant::now();
        session.next_fetch = Instant::now();
        session.tick(false).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while session.party_pending.is_some() {
            wake_rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            session.tick(false).unwrap();
        }
        let snapshot = session.build_match();
        let duo = snapshot.players.iter().find(|p| p.puuid == "duo").unwrap();
        assert_eq!(duo.hidden, hidden);
        assert_eq!(duo.visible_riot_id().is_none(), hidden);
    }

    // A dropped receiver cannot grant visibility after a newer party arrived.
    let (stale_tx, stale_rx) = channel();
    session.party_pending = Some(stale_rx);
    api.state.lock().unwrap().presences_json = presence_json(
        "PREGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "party-2",
        [0, 0],
    );
    session.next_fetch = Instant::now();
    let snapshot = session.tick(false).unwrap().unwrap();
    assert!(
        snapshot
            .players
            .iter()
            .find(|p| p.puuid == "duo")
            .unwrap()
            .tracker_url()
            .is_none()
    );
    assert!(stale_tx.send(None).is_err());

    // 3. Mid-select incognito toggle false -> ally-1's name is now fetched and displayed.
    api.state.lock().unwrap().pregame_json = Some(pregame_json(false));
    let revealed = wait_until(&mut session, &wake_rx, |m| {
        m.players
            .iter()
            .any(|p| p.puuid == "ally-1" && !p.hidden && p.riot_id == RiotId::parse("Ally#002"))
    });
    assert_eq!(revealed.phase, Phase::Select);

    // 4. PREGAME -> INGAME -> core cache reuses match on score updates and invalidates on map change or 0-0 reset.
    {
        let mut s = api.state.lock().unwrap();
        s.presences_json = presence_json(
            "INGAME",
            "/Game/Maps/Ascent/Ascent",
            "competitive",
            "party-1",
            [0, 0],
        );
    }
    let live0 = wait_until(&mut session, &wake_rx, |m| {
        m.phase == Phase::Live && m.players.len() == 2
    });
    assert_eq!(live0.score, Some([0, 0]));
    let fetches_after_enter = api.core_fetches.load(Ordering::SeqCst);
    let ids = api.id_fetches.load(Ordering::SeqCst);
    // Wait for the startup background catalog refresh to finish before injecting a synthetic update.
    let catalog_deadline = Instant::now() + Duration::from_secs(2);
    while session.catalog_refreshing.load(Ordering::Acquire) && Instant::now() < catalog_deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let fresh = Catalog::persist(
        &dir.join("changed.json"),
        HashMap::from([("jett-id".into(), "Fresh".into())]),
        HashMap::new(),
        "v".into(),
    )
    .unwrap();
    *session.catalog.write().unwrap() = Arc::new(fresh);
    let refreshed = session.tick(true).unwrap().unwrap();
    assert!(refreshed.players.iter().all(|p| p.agent == "Fresh"));
    assert_eq!(api.core_fetches.load(Ordering::SeqCst), fetches_after_enter);

    api.state.lock().unwrap().presences_json = presence_json(
        "INGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "party-1",
        [3, 2],
    );
    session.next_fetch = Instant::now();
    let live_score = session.tick(false).unwrap().unwrap();
    assert_eq!(live_score.score, Some([3, 2]));
    assert_eq!(api.id_fetches.load(Ordering::SeqCst), ids);
    assert_eq!(
        api.core_fetches.load(Ordering::SeqCst),
        fetches_after_enter,
        "CoreCache should serve score updates without refetching /core-game"
    );

    // Finish pending lookups before testing an isolated score-only wake.
    let deadline = Instant::now() + Duration::from_secs(3);
    while session.names_pending.is_some() || session.party_pending.is_some() {
        wake_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        session.tick(true).unwrap();
    }
    let before = session.projection.clone();
    let calls = api.party_fetches.load(Ordering::SeqCst);
    api.state.lock().unwrap().presences_json = presence_json(
        "INGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "party-1",
        [4, 2],
    );
    session.next_fetch = Instant::now();
    let updated = session.tick(false).unwrap().unwrap();
    assert_eq!(updated.score, Some([4, 2]));
    assert!(Arc::ptr_eq(&before.players, &updated.players));
    assert_eq!(api.party_fetches.load(Ordering::SeqCst), calls);

    // A same-ID score correction only needs the lightweight player endpoint.
    api.state.lock().unwrap().presences_json = presence_json(
        "INGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "party-1",
        [0, 0],
    );
    session.next_fetch = Instant::now();
    let _ = session.tick(true).unwrap().unwrap();
    assert_eq!(api.core_fetches.load(Ordering::SeqCst), fetches_after_enter);
    assert_eq!(api.id_fetches.load(Ordering::SeqCst), ids + 1);
    // Missed the intervening menu, select and opening 0-0 frame.
    for (score, id) in [([3, 4], "core-1"), ([1, 0], "core-2")] {
        {
            let mut state = api.state.lock().unwrap();
            state.core_id = Some(id.into());
            state.presences_json = presence_json(
                "INGAME",
                "/Game/Maps/Ascent/Ascent",
                "competitive",
                "party-1",
                score,
            );
        }
        session.next_fetch = Instant::now();
        session.tick(false).unwrap();
        assert_eq!(session.roster.match_id, id);
    }
    assert_eq!(
        api.core_fetches.load(Ordering::SeqCst),
        fetches_after_enter + 1
    );
    session.cfg.identity_refresh = Duration::ZERO;
    session.next_fetch = Instant::now();
    session.tick(false).unwrap();
    assert_eq!(api.id_fetches.load(Ordering::SeqCst), ids + 3);

    // Map change invalidates CoreCache.
    {
        let mut s = api.state.lock().unwrap();
        s.presences_json = presence_json(
            "INGAME",
            "/Game/Maps/Bind/Bind",
            "competitive",
            "party-1",
            [1, 0],
        );
        s.core_id = Some("core-3".into());
        s.core_json = Some(core_json("/Game/Maps/Bind/Bind"));
    }
    session.next_fetch = Instant::now();
    let _ = session.tick(true).unwrap().unwrap();
    assert_eq!(
        api.core_fetches.load(Ordering::SeqCst),
        fetches_after_enter + 2
    );

    // 5. INGAME -> MENUS clears roster.
    api.state.lock().unwrap().presences_json = presence_json("MENUS", "", "", "", [0, 0]);
    session.next_fetch = Instant::now();
    let back_to_menus = session.tick(true).unwrap().unwrap();
    assert_eq!(back_to_menus.phase, Phase::Waiting);
    assert!(back_to_menus.players.is_empty());

    // 6. Missing presence + game_running == false returns GameClosed.
    {
        let mut s = api.state.lock().unwrap();
        s.presences_json = r#"{"presences":[]}"#.into();
        s.game_running = false;
    }
    session.next_fetch = Instant::now();
    assert!(matches!(session.tick(true), Err(RiotError::GameClosed)));

    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn real_wakes_restore_catalog_and_retry_only_the_missing_detail_during_a_quiet_game() {
    let (dir, paths) = temp_paths("quiet");
    let cfg = RiotConfig {
        career_retry: Duration::from_millis(90),
        detail_backoff: Duration::from_millis(5),
        detail_pace: Duration::ZERO,
        live_poll: Duration::from_secs(30),
        wake_delay: Duration::from_millis(1),
        ..Default::default()
    };
    let api = FakeRiotApi::new(FakeState {
        game_running: true,
        presences_json: presence_json(
            "INGAME",
            "/Game/Maps/Ascent/Ascent",
            "competitive",
            "",
            [2, 1],
        ),
        pregame_id: None,
        pregame_json: None,
        core_id: Some("current".into()),
        core_json: Some(core_json("/Game/Maps/Ascent/Ascent")),
        party_json: None,
        names: vec![("me".into(), "You".into(), "001".into())],
    });
    api.scripted_history.store(true, Ordering::SeqCst);
    let (release, blocked) = channel();
    *api.catalog_gate.lock().unwrap() = Some(blocked);
    let (wake, rx) = channel();
    let mut session = LiveSession::new(api.clone(), paths, cfg, wake);
    let first = session.tick(true).unwrap().unwrap();
    assert!(first.players[0].agent.is_empty());
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_partial = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "recovery missed its scheduled wake"
        );
        let changed = crate::wait_or_wake(
            &rx,
            session.time_until_fetch().min(Duration::from_millis(300)),
            cfg.wake_delay,
        );
        if !changed && !session.fetch_due() {
            continue;
        }
        let Some(game) = session.tick(changed).unwrap() else {
            continue;
        };
        let me = game.players.iter().find(|p| p.local).unwrap();
        if let rucon_core::Stats::Ready(stats) = me.stats {
            saw_partial |= stats.games == 1;
            if stats.games == 2 && me.agent == "Jett" {
                assert!(game.players.iter().any(|p| !p.local && p.name_unavailable));
                break;
            }
        }
    }
    assert!(saw_partial);
    assert_eq!(api.list_fetches.load(Ordering::SeqCst), 1);
    assert_eq!(api.first_fetches.load(Ordering::SeqCst), 1);
    assert_eq!(api.retry_fetches.load(Ordering::SeqCst), 2);
    assert_eq!(api.core_fetches.load(Ordering::SeqCst), 1);
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn unrelated_lobby_party_presence_does_not_flicker_incognito_duo() {
    let (dir, paths) = temp_paths("party-flicker");
    let cfg = RiotConfig {
        name_retry_wait: Duration::from_millis(20),
        detail_pace: Duration::ZERO,
        ..RiotConfig::default()
    };
    let encode_private = |loop_state: &str, party: &str| {
        let private = serde_json::json!({
            "sessionLoopState": loop_state,
            "matchPresenceData": {
                "sessionLoopState": loop_state,
                "matchMap": "/Game/Maps/Ascent/Ascent",
                "queueId": "competitive",
            },
            "partyId": party,
        });
        STANDARD.encode(private.to_string())
    };
    let presences_with = |extra: Vec<(&str, &str)>| {
        let mut list = vec![serde_json::json!({
            "puuid": "me",
            "product": "valorant",
            "private": encode_private("PREGAME", "party-1"),
        })];
        for (puuid, party) in extra {
            list.push(serde_json::json!({
                "puuid": puuid,
                "product": "valorant",
                "private": encode_private("PREGAME", party),
            }));
        }
        serde_json::json!({ "presences": list }).to_string()
    };

    let api = FakeRiotApi::new(FakeState {
        game_running: true,
        presences_json: presences_with(vec![]),
        pregame_id: Some("pre-1".into()),
        pregame_json: Some(pregame_json(true)),
        core_id: None,
        core_json: None,
        party_json: Some(
            r#"{"ID":"party-1","Members":[{"Subject":"me"},{"Subject":"duo"}]}"#.into(),
        ),
        names: vec![
            ("me".into(), "Me".into(), "001".into()),
            ("ally-1".into(), "Ally".into(), "002".into()),
            ("duo".into(), "Duo".into(), "003".into()),
        ],
    });
    let (wake_tx, wake_rx) = channel();
    let mut session = LiveSession::new(api.clone(), paths, cfg, wake_tx);

    let _ = wait_until(&mut session, &wake_rx, |m| {
        m.phase == Phase::Select
            && m.players
                .iter()
                .any(|p| p.puuid == "duo" && !p.hidden && p.riot_id == RiotId::parse("Duo#003"))
    });
    let party_calls_before = api.party_fetches.load(Ordering::SeqCst);

    // An unrelated player's presence party appears; duo must stay revealed with no extra party fetch.
    api.state.lock().unwrap().presences_json = presences_with(vec![("ally-1", "other-party")]);
    session.next_fetch = Instant::now();
    let snapshot = session.tick(false).unwrap().unwrap();
    let duo = snapshot.players.iter().find(|p| p.puuid == "duo").unwrap();
    assert!(!duo.hidden);
    assert_eq!(duo.riot_id, RiotId::parse("Duo#003"));
    assert_eq!(api.party_fetches.load(Ordering::SeqCst), party_calls_before);

    // If duo itself reports a different partyId in presence, duo must be hidden immediately.
    api.state.lock().unwrap().presences_json =
        presences_with(vec![("ally-1", "other-party"), ("duo", "other-party")]);
    session.next_fetch = Instant::now();
    let conflict = session.tick(false).unwrap().unwrap();
    let duo = conflict.players.iter().find(|p| p.puuid == "duo").unwrap();
    assert!(duo.hidden);
    assert_eq!(duo.riot_id, None);

    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn non_competitive_pregame_leaves_zero_tier_unhydrated_and_custom_filters_observers() {
    let (dir, paths) = temp_paths("custom-and-pregame");
    let cfg = RiotConfig {
        detail_pace: Duration::ZERO,
        ..RiotConfig::default()
    };
    let swiftplay_pregame = serde_json::json!({
        "MapID": "/Game/Maps/Ascent/Ascent",
        "QueueID": "swiftplay",
        "AllyTeam": {
            "Players": [
                {
                    "Subject": "me",
                    "CharacterID": "jett-id",
                    "CharacterSelectionState": "locked",
                    "CompetitiveTier": 0,
                    "PlayerIdentity": { "Incognito": false, "AccountLevel": 50 }
                }
            ]
        }
    })
    .to_string();
    let custom_core = serde_json::json!({
        "MapID": "/Game/Maps/Ascent/Ascent",
        "ProvisioningFlow": "CustomGame",
        "Players": [
            {
                "Subject": "me",
                "TeamID": "Blue",
                "CharacterID": "jett-id",
                "IsCoach": false,
                "PlayerIdentity": { "Incognito": false, "AccountLevel": 50 }
            },
            {
                "Subject": "obs-1",
                "TeamID": "Neutral",
                "CharacterID": "",
                "IsCoach": false,
                "PlayerIdentity": { "Incognito": false, "AccountLevel": 10 }
            },
            {
                "Subject": "enemy-1",
                "TeamID": "Red",
                "CharacterID": "jett-id",
                "IsCoach": false,
                "PlayerIdentity": { "Incognito": false, "AccountLevel": 90 }
            }
        ]
    })
    .to_string();

    let api = FakeRiotApi::new(FakeState {
        game_running: true,
        presences_json: presence_json(
            "PREGAME",
            "/Game/Maps/Ascent/Ascent",
            "swiftplay",
            "",
            [0, 0],
        ),
        pregame_id: Some("pre-sw".into()),
        pregame_json: Some(swiftplay_pregame),
        core_id: Some("custom-1".into()),
        core_json: Some(custom_core),
        party_json: None,
        names: vec![("me".into(), "Me".into(), "001".into())],
    });
    let (wake_tx, _) = channel();
    let mut session = LiveSession::new(api.clone(), paths, cfg, wake_tx);

    // Non-Competitive pregame tier 0 must remain None (not flash Unrated before MMR loads).
    let select = session.tick(true).unwrap().unwrap();
    assert_eq!(select.mode, Mode::Swiftplay);
    assert_eq!(select.players[0].rank, None);

    // Custom game ProvisioningFlow must classify as Mode::Custom even when presence queue is stale,
    // preserve live score, reuse CoreCache on subsequent ticks, and filter out Neutral/Observer spectators.
    api.state.lock().unwrap().presences_json = presence_json(
        "INGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "",
        [3, 2],
    );
    session.next_fetch = Instant::now();
    let live = session.tick(true).unwrap().unwrap();
    assert_eq!(live.mode, Mode::Custom);
    assert_eq!(live.score, Some([3, 2]));
    assert_eq!(live.players.len(), 2);
    assert!(!live.players.iter().any(|p| p.puuid == "obs-1"));
    assert_eq!(api.id_fetches.load(Ordering::SeqCst), 1);

    // Subsequent score tick with stale presence queue reuses CoreCache without polling core_match_id.
    api.state.lock().unwrap().presences_json = presence_json(
        "INGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "",
        [4, 2],
    );
    session.next_fetch = Instant::now();
    let updated = session.tick(false).unwrap().unwrap();
    assert_eq!(updated.score, Some([4, 2]));
    assert_eq!(api.id_fetches.load(Ordering::SeqCst), 1);

    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn custom_game_observer_splits_blue_and_red_instead_of_merging_all_into_opponents() {
    let (dir, paths) = temp_paths("custom-observer");
    let cfg = RiotConfig {
        detail_pace: Duration::ZERO,
        ..RiotConfig::default()
    };
    let custom_core = serde_json::json!({
        "MapID": "/Game/Maps/Ascent/Ascent",
        "ProvisioningFlow": "CustomGame",
        "Players": [
            { "Subject": "me", "TeamID": "Neutral", "CharacterID": null, "IsCoach": false },
            { "Subject": "blue-1", "TeamID": "Blue", "CharacterID": "jett-id", "IsCoach": false },
            { "Subject": "red-1", "TeamID": "Red", "CharacterID": "jett-id", "IsCoach": false }
        ]
    })
    .to_string();
    let api = FakeRiotApi::new(FakeState {
        game_running: true,
        presences_json: presence_json(
            "INGAME",
            "/Game/Maps/Ascent/Ascent",
            "competitive",
            "",
            [1, 0],
        ),
        pregame_id: None,
        pregame_json: None,
        core_id: Some("obs-match".into()),
        core_json: Some(custom_core),
        party_json: None,
        names: vec![],
    });
    let (wake_tx, _) = channel();
    let mut session = LiveSession::new(api, paths, cfg, wake_tx);
    let live = session.tick(true).unwrap().unwrap();
    assert_eq!(live.mode, Mode::Custom);
    assert_eq!(live.players.len(), 2);
    assert_eq!(live.players.iter().filter(|p| p.teammate).count(), 1);
    assert_eq!(live.players.iter().filter(|p| !p.teammate).count(), 1);
    drop(session);
    let _ = std::fs::remove_dir_all(dir);
}
