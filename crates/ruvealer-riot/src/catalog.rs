//! Agent and map names from the public valorant-api.com catalog, cached on
//! disk so names still resolve when that service is unreachable.

use crate::client::Riot;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, env, fs, path::PathBuf};

#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct Catalog {
    agents: HashMap<String, String>,
    maps: HashMap<String, String>,
    #[serde(default)]
    version: String,
}

#[derive(Deserialize)]
struct List<T> {
    data: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    uuid: String,
    display_name: String,
    #[serde(default)]
    map_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    riot_client_version: String,
}

fn cache_path() -> PathBuf {
    PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Ruvealer/catalog.json")
}

impl Catalog {
    pub(crate) fn load(riot: &Riot) -> Self {
        let fetched = (|| {
            let agents: List<Vec<Item>> =
                riot.public("https://valorant-api.com/v1/agents?isPlayableCharacter=true").ok()?;
            let maps: List<Vec<Item>> = riot.public("https://valorant-api.com/v1/maps").ok()?;
            let version = riot
                .public::<List<Version>>("https://valorant-api.com/v1/version")
                .map(|v| v.data.riot_client_version)
                .unwrap_or_default();
            Some(Self {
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
            })
        })();
        let path = cache_path();
        match fetched {
            Some(catalog) if !catalog.agents.is_empty() => {
                if let Ok(json) = serde_json::to_vec(&catalog) {
                    let _ = fs::create_dir_all(path.parent().unwrap());
                    let _ = fs::write(&path, json);
                }
                catalog
            }
            _ => fs::read(&path)
                .ok()
                .and_then(|raw| serde_json::from_slice(&raw).ok())
                .unwrap_or_default(),
        }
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
