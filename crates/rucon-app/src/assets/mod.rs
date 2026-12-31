//! Embedded raster portraits, rank emblems, and procedural vector graphics.

pub(crate) mod vectors;

use crate::ui::{components::bold, theme::colors};
use gpui::{Div, Image, ImageFormat, div, img, prelude::*, px, rgb};
use rucon_core::RankTier;
use std::sync::{Arc, OnceLock};

const AGENT_ASSETS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/agents.rs"));
const RANK_ASSETS: &[(u8, &[u8])] = include!(concat!(env!("OUT_DIR"), "/ranks.rs"));

fn decode_cached<K: Ord>(
    assets: &[(K, &[u8])],
    cache: &OnceLock<Vec<OnceLock<Arc<Image>>>>,
    key: &K,
) -> Option<Arc<Image>> {
    let idx = assets.binary_search_by_key(&key, |(k, _)| k).ok()?;
    let slots = cache.get_or_init(|| assets.iter().map(|_| OnceLock::new()).collect());
    Some(
        slots[idx]
            .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, assets[idx].1.to_vec())))
            .clone(),
    )
}

fn agent_image(name: &str) -> Option<Arc<Image>> {
    static CACHE: OnceLock<Vec<OnceLock<Arc<Image>>>> = OnceLock::new();
    let mut buf = [0u8; 32];
    let mut len = 0usize;
    for b in name.trim().bytes() {
        if b == b'/' {
            continue;
        }
        if len >= buf.len() {
            return None;
        }
        buf[len] = b.to_ascii_lowercase();
        len += 1;
    }
    let key = std::str::from_utf8(&buf[..len]).ok()?;
    decode_cached(AGENT_ASSETS, &CACHE, &key)
}

fn rank_image(tier: u8) -> Option<Arc<Image>> {
    static CACHE: OnceLock<Vec<OnceLock<Arc<Image>>>> = OnceLock::new();
    decode_cached(RANK_ASSETS, &CACHE, &tier)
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
