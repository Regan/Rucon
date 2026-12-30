use gpui::{Div, Image, ImageFormat, div, img, prelude::*, px, rgb};
use std::sync::{Arc, OnceLock};

const ASSETS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/agents.rs"));
const RANKS: &[(u8, &[u8])] = include!(concat!(env!("OUT_DIR"), "/ranks.rs"));

#[cfg(test)]
fn agents() -> impl Iterator<Item = String> {
    ASSETS.iter().map(|(name, _)| match *name {
        "kayo" => "KAY/O".into(),
        s => format!("{}{}", s[..1].to_uppercase(), &s[1..]),
    })
}

fn icon(name: &str) -> Option<Arc<Image>> {
    static CACHE: OnceLock<Vec<OnceLock<Arc<Image>>>> = OnceLock::new();
    let key = name.trim().to_ascii_lowercase().replace('/', "");
    let i = ASSETS.binary_search_by_key(&key.as_str(), |a| a.0).ok()?;
    let cache = CACHE.get_or_init(|| ASSETS.iter().map(|_| OnceLock::new()).collect());
    Some(
        cache[i]
            .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, ASSETS[i].1.to_vec())))
            .clone(),
    )
}

fn rank_image(tier: u8) -> Option<Arc<Image>> {
    static CACHE: OnceLock<Vec<OnceLock<Arc<Image>>>> = OnceLock::new();
    let i = RANKS.binary_search_by_key(&tier, |r| r.0).ok()?;
    let cache = CACHE.get_or_init(|| RANKS.iter().map(|_| OnceLock::new()).collect());
    Some(
        cache[i]
            .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, RANKS[i].1.to_vec())))
            .clone(),
    )
}

pub(super) fn portrait(name: &str, side: f32, ally: bool) -> Div {
    let tile = div()
        .size(px(side))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(rgb(if ally { 0x20434a } else { 0x4a283a }));
    if let Some(image) = icon(name) {
        tile.child(img(image).size(px(side)).rounded(px(4.)))
    } else {
        tile.child(super::components::bold("?", 18., super::theme::MID))
    }
}

pub(super) fn rank_icon(tier: u8, side: f32) -> Option<Div> {
    let image = rank_image(tier)?;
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
    fn portraits_are_small_and_cached() {
        assert_eq!(agents().count(), 30);
        for name in agents() {
            let loaded = icon(&name).unwrap();
            let decoded = image::load_from_memory(loaded.bytes()).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (96, 96));
            assert!(Arc::ptr_eq(&loaded, &icon(&name.to_uppercase()).unwrap()));
        }
        assert!(icon("KAY/O").is_some());
        assert!(icon("").is_none());
        let preview = ruvealer_core::Tracker::new(Some(ruvealer_core::Preview::Live));
        for player in &preview.game().players {
            assert!(icon(&player.agent).is_some());
        }
    }

    #[test]
    fn rank_icons_are_embedded_and_cached() {
        assert_eq!(RANKS.len(), 26);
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
