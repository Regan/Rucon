//! Match History list and full Post-Game Scoreboard detail views.

mod list;
mod scoreboard;

use crate::{
    assets::vectors,
    ui::{
        TrackerWindow,
        components::{bold, button, open_external_url, tooltip_view},
        theme::colors,
    },
};
use gpui::{prelude::*, *};
use rucon_core::{Outcome, Tracker};
use std::time::{SystemTime, UNIX_EPOCH};

pub(in crate::ui) fn render(
    tracker: &Tracker,
    scroll: &ScrollHandle,
    cx: &Context<TrackerWindow>,
) -> Div {
    if let Some(id) = tracker.selected_match()
        && let Some(entry) = tracker.history().find(id)
    {
        return scoreboard::render_detail(entry, cx);
    }
    list::render_list(tracker, scroll, cx)
}

fn rr_change(delta: i32) -> Div {
    let (text, color) = match delta.cmp(&0) {
        std::cmp::Ordering::Greater => (format!("+{delta} RR"), colors::ACCENT_MINT),
        std::cmp::Ordering::Less => (format!("{delta} RR"), colors::ACCENT_RED),
        std::cmp::Ordering::Equal => ("0 RR".to_owned(), colors::TEXT_SECONDARY),
    };
    bold(text, 12., color)
}

pub(super) const fn outcome_style(outcome: Outcome, verbose: bool) -> (&'static str, u32) {
    match (outcome, verbose) {
        (Outcome::Win, false) => ("WIN", colors::ACCENT_MINT),
        (Outcome::Win, true) => ("VICTORY", colors::ACCENT_MINT),
        (Outcome::Loss, false) => ("LOSS", colors::ACCENT_RED),
        (Outcome::Loss, true) => ("DEFEAT", colors::ACCENT_RED),
        (Outcome::Draw, _) => ("DRAW", colors::ACCENT_GOLD),
    }
}

/// Shared Tracker.gg match report button with hover tooltip, used on both list cards
/// and the post-game scoreboard header.
pub(super) fn open_match_button(
    id: impl Into<ElementId>,
    url: String,
    compact: bool,
    stop_propagation: bool,
) -> Stateful<Div> {
    let mut btn = button(id, "Open match", false)
        .gap(px(6.))
        .child(vectors::external_link(12., colors::TEXT_SECONDARY))
        .tooltip(|_, cx| {
            tooltip_view(
                "View Match on Tracker.gg",
                "Open full match report in your browser",
                cx,
            )
        })
        .on_click(move |_, _, cx| {
            if stop_propagation {
                cx.stop_propagation();
            }
            open_external_url(&url, cx);
        });
    if compact {
        btn = btn.h(px(26.)).px(px(10.)).ml(px(8.)).flex_shrink_0();
    }
    btn
}

pub(super) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

pub(super) fn format_time_ago_at(started_ms: u64, now_ms: u64) -> String {
    if started_ms == 0 {
        return String::new();
    }
    format_elapsed_secs(now_ms.saturating_sub(started_ms) / 1000)
}

pub(super) fn format_time_ago(started_ms: u64) -> String {
    if started_ms == 0 {
        return String::new();
    }
    format_time_ago_at(started_ms, now_millis())
}

fn format_elapsed_secs(secs: u64) -> String {
    if secs < 60 {
        "Just now".into()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}

#[cfg(test)]
mod tests {
    use super::format_elapsed_secs;

    #[test]
    fn formats_relative_elapsed_timestamps() {
        assert_eq!(format_elapsed_secs(0), "Just now");
        assert_eq!(format_elapsed_secs(59), "Just now");
        assert_eq!(format_elapsed_secs(60), "1m ago");
        assert_eq!(format_elapsed_secs(3599), "59m ago");
        assert_eq!(format_elapsed_secs(7200), "2h ago");
        assert_eq!(format_elapsed_secs(172_800), "2d ago");
    }
}
