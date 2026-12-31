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
use rucon_core::RiotId;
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
    name_fetches: AtomicUsize,
    party_fetches: AtomicUsize,
}

impl FakeRiotApi {
    fn new(state: FakeState) -> Arc<Self> {
        Arc::new(Self {
            state: std::sync::Mutex::new(state),
            core_fetches: AtomicUsize::new(0),
            name_fetches: AtomicUsize::new(0),
            party_fetches: AtomicUsize::new(0),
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
        self.core_fetches.fetch_add(1, Ordering::SeqCst);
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
    fn match_history(&self, _: &str, _: usize, _: Option<&str>) -> Result<MatchHistoryResponse> {
        Ok(MatchHistoryResponse { history: vec![] })
    }
    fn match_details(&self, _: &str) -> Result<MatchDetailsResponse> {
        Err(RiotError::NotFound)
    }
    fn competitive_updates(&self, _: &str, _: usize) -> Result<CompetitiveUpdates> {
        Err(RiotError::NotFound)
    }
    fn catalog_agents(&self) -> Option<HashMap<String, String>> {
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
        party_json: Some(r#"{"Members":[{"Subject":"me"},{"Subject":"duo"}]}"#.into()),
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

    api.state.lock().unwrap().presences_json = presence_json(
        "INGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "party-1",
        [3, 2],
    );
    session.next_fetch = Instant::now();
    let live_score = session.tick(true).unwrap().unwrap();
    assert_eq!(live_score.score, Some([3, 2]));
    assert_eq!(
        api.core_fetches.load(Ordering::SeqCst),
        fetches_after_enter,
        "CoreCache should serve score updates without refetching /core-game"
    );

    // Score reset to [0,0] after rounds played invalidates CoreCache.
    api.state.lock().unwrap().presences_json = presence_json(
        "INGAME",
        "/Game/Maps/Ascent/Ascent",
        "competitive",
        "party-1",
        [0, 0],
    );
    session.next_fetch = Instant::now();
    let _ = session.tick(true).unwrap().unwrap();
    assert_eq!(
        api.core_fetches.load(Ordering::SeqCst),
        fetches_after_enter + 1
    );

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
