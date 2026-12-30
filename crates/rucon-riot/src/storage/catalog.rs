//! Agent and map metadata fetched from `valorant-api.com`, cached on disk.
//!
//! The session requests agents, maps and the client version on shared workers.
//! A warm session uses the disk cache while a refresh is in progress.

use crate::transport::RiotClient;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path};

#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct Catalog {
    agents: HashMap<String, String>,
    maps: HashMap<String, String>,
    #[serde(default)]
    version: String,
}

#[derive(Deserialize)]
struct ApiResponse<T> {
    data: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogItem {
    uuid: String,
    display_name: String,
    #[serde(default)]
    map_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VersionData {
    riot_client_version: String,
}

impl Catalog {
    /// Loads the cached catalog from disk without making any network requests.
    pub(crate) fn load_cached(cache_path: &Path) -> Self {
        super::read_cache(cache_path).unwrap_or_default()
    }

    pub(crate) fn fetch_agents(client: &RiotClient) -> Option<HashMap<String, String>> {
        let agents = client
            .public::<ApiResponse<Vec<CatalogItem>>>(
                "https://valorant-api.com/v1/agents?isPlayableCharacter=true",
            )
            .ok()?;
        Some(
            agents
                .data
                .into_iter()
                .map(|a| (a.uuid.to_ascii_lowercase(), a.display_name))
                .collect(),
        )
    }

    pub(crate) fn fetch_maps(client: &RiotClient) -> Option<HashMap<String, String>> {
        let maps = client
            .public::<ApiResponse<Vec<CatalogItem>>>("https://valorant-api.com/v1/maps")
            .ok()?;
        Some(
            maps.data
                .into_iter()
                .filter_map(|m| Some((m.map_url?.to_ascii_lowercase(), m.display_name)))
                .collect(),
        )
    }

    pub(crate) fn fetch_version(client: &RiotClient) -> String {
        client
            .public::<ApiResponse<VersionData>>("https://valorant-api.com/v1/version")
            .map(|v| v.data.riot_client_version)
            .unwrap_or_default()
    }

    pub(crate) fn persist(
        cache_path: &Path,
        agents: HashMap<String, String>,
        maps: HashMap<String, String>,
        version: String,
    ) -> Option<Self> {
        if agents.is_empty() {
            return None;
        }
        let catalog = Self {
            agents,
            maps,
            version,
        };
        super::write_json_atomic(cache_path, &catalog);
        Some(catalog)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    pub(crate) fn version(&self) -> &str {
        &self.version
    }

    pub(crate) fn agent(&self, id: &str) -> String {
        self.agents
            .get(&id.to_ascii_lowercase())
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn map(&self, path: &str) -> String {
        if let Some(name) = self.maps.get(&path.to_ascii_lowercase()) {
            return name.clone();
        }
        path.rsplit('/').next().unwrap_or_default().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_catalog_refresh_keeps_the_last_usable_version() {
        let path = std::env::temp_dir().join(format!("rucon-catalog-{}.json", std::process::id()));
        let agents = HashMap::from([("agent".into(), "Jett".into())]);
        let maps = HashMap::from([("map".into(), "Ascent".into())]);
        Catalog::persist(&path, agents, maps, "one".into()).unwrap();
        assert!(Catalog::persist(&path, HashMap::new(), HashMap::new(), "two".into()).is_none());
        let restored = Catalog::load_cached(&path);
        let _ = std::fs::remove_file(path);
        assert_eq!(restored.version(), "one");
        assert_eq!(restored.agent("AGENT"), "Jett");
        assert_eq!(restored.map("MAP"), "Ascent");
    }
}
