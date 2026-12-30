//! Embedded raster portraits, rank emblems, and procedural vector graphics.

pub(crate) mod vectors;

use crate::ui::{components::bold, theme::colors};
use gpui::{Div, Image, ImageFormat, div, img, prelude::*, px, rgb};
use ruvealer_core::RankTier;
use std::sync::{Arc, OnceLock};

const AGENT_ASSETS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/agents.rs"));
const RANK_ASSETS: &[(u8, &[u8])] = include!(concat!(env!("OUT_DIR"), "/ranks.rs"));

fn agent_image(name: &str) -> Option<Arc<Image>> {
    static CACHE: OnceLock<Vec<OnceLock<Arc<Image>>>> = OnceLock::new();
    let key = name.trim().to_ascii_lowercase().replace('/', "");
    let idx = AGENT_ASSETS
        .binary_search_by_key(&key.as_str(), |a| a.0)
        .ok()?;
    let cache = CACHE.get_or_init(|| AGENT_ASSETS.iter().map(|_| OnceLock::new()).collect());
    Some(
        cache[idx]
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    AGENT_ASSETS[idx].1.to_vec(),
                ))
            })
            .clone(),
    )
}

fn rank_image(tier: u8) -> Option<Arc<Image>> {
    static CACHE: OnceLock<Vec<OnceLock<Arc<Image>>>> = OnceLock::new();
    let idx = RANK_ASSETS.binary_search_by_key(&tier, |r| r.0).ok()?;
    let cache = CACHE.get_or_init(|| RANK_ASSETS.iter().map(|_| OnceLock::new()).collect());
    Some(
        cache[idx]
            .get_or_init(|| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    RANK_ASSETS[idx].1.to_vec(),
                ))
            })
            .clone(),
    )
}

pub(crate) fn agent_portrait(name: &str, side: f32, ally: bool) -> Div {
    let tile = div()
        .size(px(side))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(rgb(if ally {
            colors::ALLY_TILE_BG
        } else {
            colors::ENEMY_TILE_BG
        }));
    if let Some(image) = agent_image(name) {
        tile.child(img(image).size(px(side)).rounded(px(4.)))
    } else {
        tile.child(bold("?", 18., colors::TEXT_SECONDARY))
    }
}

pub(crate) fn rank_icon(tier: RankTier, side: f32) -> Option<Div> {
    let image = rank_image(tier.as_u8())?;
    Some(
        div()
            .size(px(side))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(img(image).size(px(side))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvealer_core::{Preview, Tracker};

    #[test]
    fn agent_portraits_are_embedded_and_cached() {
        assert_eq!(AGENT_ASSETS.len(), 30);
        for &(name, _) in AGENT_ASSETS {
            let loaded = agent_image(name).unwrap();
            let decoded = image::load_from_memory(loaded.bytes()).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (96, 96));
            assert!(Arc::ptr_eq(
                &loaded,
                &agent_image(&name.to_uppercase()).unwrap()
            ));
        }
        assert!(agent_image("KAY/O").is_some());
        assert!(agent_image("").is_none());

        let preview = Tracker::new(Some(Preview::Live));
        for player in &preview.game().players {
            assert!(agent_image(&player.agent).is_some());
        }
    }

    #[test]
    fn rank_icons_are_embedded_and_cached() {
        assert_eq!(RANK_ASSETS.len(), 26);
        for tier in std::iter::once(0u8).chain(3..=27) {
            let loaded = rank_image(tier).unwrap();
            let decoded = image::load_from_memory(loaded.bytes()).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (64, 64));
            assert!(Arc::ptr_eq(&loaded, &rank_image(tier).unwrap()));
        }
        assert!(rank_image(1).is_none());
        assert!(rank_image(28).is_none());
    }
}
