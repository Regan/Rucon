//! Agent and map metadata fetched from `valorant-api.com`, cached on disk.
//!
//! Cold fetches request `/agents`, `/maps`, and `/version` concurrently via
//! scoped threads; warm startups load the disk cache immediately and refresh
//! asynchronously in the background.

use crate::transport::RiotClient;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::Path, thread};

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
        fs::read(cache_path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default()
    }

    /// Fetches agents, maps, and client version concurrently and persists to disk.
    pub(crate) fn fetch_remote(client: &RiotClient, cache_path: &Path) -> Option<Self> {
        let (agents, maps, version) = thread::scope(|s| {
            let agents = s.spawn(|| {
                client
                    .public::<ApiResponse<Vec<CatalogItem>>>(
                        "https://valorant-api.com/v1/agents?isPlayableCharacter=true",
                    )
                    .ok()
            });
            let maps = s.spawn(|| {
                client
                    .public::<ApiResponse<Vec<CatalogItem>>>("https://valorant-api.com/v1/maps")
                    .ok()
            });
            let version = s.spawn(|| {
                client
                    .public::<ApiResponse<VersionData>>("https://valorant-api.com/v1/version")
                    .map(|v| v.data.riot_client_version)
                    .unwrap_or_default()
            });
            (
                agents.join().ok().flatten(),
                maps.join().ok().flatten(),
                version.join().unwrap_or_default(),
            )
        });

        let agents = agents?;
        let maps = maps?;
        let catalog = Self {
            agents: agents
                .data
                .into_iter()
                .map(|a| (a.uuid.to_ascii_lowercase(), a.display_name))
                .collect(),
            maps: maps
                .data
                .into_iter()
                .filter_map(|m| Some((m.map_url?.to_ascii_lowercase(), m.display_name)))
                .collect(),
            version,
        };
        if catalog.agents.is_empty() {
            return None;
        }
        if let Ok(json) = serde_json::to_vec(&catalog) {
            if let Some(dir) = cache_path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(cache_path, json);
        }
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
