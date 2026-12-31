//! Object-safe trait seam abstracting Riot Client, VALORANT shard, and catalog HTTP calls
//! so `LiveSession`, `CareerService`, and `MatchHistoryService` can be tested offline.

use super::{RiotClient, client::is_safe_path_segment};
use crate::{
    dto::{
        live::{CoreGameMatch, MatchRef, Party, PregameMatch},
        match_data::{MatchDetailsResponse, MatchHistoryResponse, NameEntry},
        mmr::{CompetitiveUpdates, ContentResponse, MmrResponse},
        presence::PresenceList,
    },
    error::{Result, RiotError},
    repositories::MatchProvider,
    storage::Catalog,
};
use std::{collections::HashMap, sync::Arc};

pub(crate) trait RiotApi: Send + Sync {
    fn puuid(&self) -> &str;
    fn region(&self) -> &str;
    fn local_port(&self) -> u16;
    fn local_basic_auth(&self) -> &str;
    fn set_version(&self, version: &str);
    fn set_fallback_version(&self, version: &str);
    fn game_running(&self) -> Result<bool>;
    fn presences(&self) -> Result<PresenceList>;
    fn pregame_match_id(&self, puuid: &str) -> Result<MatchRef>;
    fn pregame_match(&self, match_id: &str) -> Result<PregameMatch>;
    fn core_match_id(&self, puuid: &str) -> Result<MatchRef>;
    fn core_match(&self, match_id: &str) -> Result<CoreGameMatch>;
    fn party(&self, party_id: &str) -> Result<Party>;
    fn resolve_names(&self, puuids: &[String]) -> Result<Vec<NameEntry>>;
    fn mmr(&self, puuid: &str) -> Result<MmrResponse>;
    fn content(&self) -> Result<ContentResponse>;
    fn match_history(
        &self,
        puuid: &str,
        end_index: usize,
        queue: Option<&str>,
    ) -> Result<MatchHistoryResponse>;
    fn match_details(&self, match_id: &str) -> Result<MatchDetailsResponse>;
    fn competitive_updates(&self, puuid: &str, end_index: usize) -> Result<CompetitiveUpdates>;
    fn catalog_agents(&self) -> Option<HashMap<String, String>>;
    fn catalog_maps(&self) -> Option<HashMap<String, String>>;
    fn catalog_version(&self) -> String;
}

impl RiotApi for RiotClient {
    fn puuid(&self) -> &str {
        &self.puuid
    }

    fn region(&self) -> &str {
        &self.region
    }

    fn local_port(&self) -> u16 {
        RiotClient::local_port(self)
    }

    fn local_basic_auth(&self) -> &str {
        RiotClient::local_basic_auth(self)
    }

    fn set_version(&self, version: &str) {
        RiotClient::set_version(self, version);
    }

    fn set_fallback_version(&self, version: &str) {
        RiotClient::set_fallback_version(self, version);
    }

    fn game_running(&self) -> Result<bool> {
        RiotClient::game_running(self)
    }

    fn presences(&self) -> Result<PresenceList> {
        self.check_account()?;
        match self.local("/chat/v4/presences") {
            Err(RiotError::NotFound) => Ok(PresenceList::default()),
            Err(RiotError::Http(_)) => Err(RiotError::ClientClosed),
            other => other,
        }
    }

    fn pregame_match_id(&self, puuid: &str) -> Result<MatchRef> {
        if !is_safe_path_segment(puuid) {
            return Err(RiotError::NotFound);
        }
        self.glz(&format!("/pregame/v1/players/{puuid}"))
    }

    fn pregame_match(&self, match_id: &str) -> Result<PregameMatch> {
        if !is_safe_path_segment(match_id) {
            return Err(RiotError::NotFound);
        }
        self.glz(&format!("/pregame/v1/matches/{match_id}"))
    }

    fn core_match_id(&self, puuid: &str) -> Result<MatchRef> {
        if !is_safe_path_segment(puuid) {
            return Err(RiotError::NotFound);
        }
        self.glz(&format!("/core-game/v1/players/{puuid}"))
    }

    fn core_match(&self, match_id: &str) -> Result<CoreGameMatch> {
        if !is_safe_path_segment(match_id) {
            return Err(RiotError::NotFound);
        }
        self.glz(&format!("/core-game/v1/matches/{match_id}"))
    }

    fn party(&self, party_id: &str) -> Result<Party> {
        if !is_safe_path_segment(party_id) {
            return Err(RiotError::NotFound);
        }
        self.glz(&format!("/parties/v1/parties/{party_id}"))
    }

    fn resolve_names(&self, puuids: &[String]) -> Result<Vec<NameEntry>> {
        self.pd_put("/name-service/v2/players", puuids)
    }

    fn mmr(&self, puuid: &str) -> Result<MmrResponse> {
        if !is_safe_path_segment(puuid) {
            return Err(RiotError::NotFound);
        }
        self.pd(&format!("/mmr/v1/players/{puuid}"))
    }

    fn content(&self) -> Result<ContentResponse> {
        self.shared("/content-service/v3/content")
    }

    fn match_history(
        &self,
        puuid: &str,
        end_index: usize,
        queue: Option<&str>,
    ) -> Result<MatchHistoryResponse> {
        if !is_safe_path_segment(puuid) {
            return Err(RiotError::NotFound);
        }
        let path = match queue {
            Some(queue) => {
                if !is_safe_path_segment(queue) {
                    return Err(RiotError::NotFound);
                }
                format!(
                    "/match-history/v1/history/{puuid}?startIndex=0&endIndex={end_index}&queue={queue}"
                )
            }
            None => format!("/match-history/v1/history/{puuid}?startIndex=0&endIndex={end_index}"),
        };
        self.pd(&path)
    }

    fn match_details(&self, match_id: &str) -> Result<MatchDetailsResponse> {
        if !is_safe_path_segment(match_id) {
            return Err(RiotError::NotFound);
        }
        self.pd(&format!("/match-details/v1/matches/{match_id}"))
    }

    fn competitive_updates(&self, puuid: &str, end_index: usize) -> Result<CompetitiveUpdates> {
        if !is_safe_path_segment(puuid) {
            return Err(RiotError::NotFound);
        }
        self.pd(&format!(
            "/mmr/v1/players/{puuid}/competitiveupdates?startIndex=0&endIndex={end_index}&queue=competitive"
        ))
    }

    fn catalog_agents(&self) -> Option<HashMap<String, String>> {
        Catalog::fetch_agents(self)
    }

    fn catalog_maps(&self) -> Option<HashMap<String, String>> {
        Catalog::fetch_maps(self)
    }

    fn catalog_version(&self) -> String {
        Catalog::fetch_version(self)
    }
}

/// Adapts any `Arc<dyn RiotApi>` to `MatchProvider` for `MatchRepository`.
pub(crate) struct ApiMatchProvider(pub(crate) Arc<dyn RiotApi>);

impl MatchProvider for ApiMatchProvider {
    fn fetch(&self, id: &str) -> Result<MatchDetailsResponse> {
        self.0.match_details(id)
    }
}
