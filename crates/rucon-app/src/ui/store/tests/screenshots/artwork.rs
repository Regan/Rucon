//! README artwork uses the packaged icon, in-app vector shapes and theme.
//! The UI captures themselves go straight through TrackerWindow and OverlayWindow.
use super::capture;
use crate::{
    assets::vectors,
    hotkey::GlobalHotkey,
    ui::{
        components::{bold, label, row},
        theme::colors::*,
    },
};
use gpui::{prelude::*, *};
use std::{path::Path, sync::Arc};

struct Artwork {
    name: &'static str,
    shortcut: &'static str,
}

pub(super) async fn render(cx: &mut AsyncApp, output: &Path) {
    let shortcut = GlobalHotkey::new().expect("Windows hotkey manager").label();
    for (name, height) in [
        ("rucon-banner", 248.),
        ("architecture", 456.),
        ("data-flow", 456.),
        ("career-pipeline", 456.),
    ] {
        let width = 1200.;
        let handle = cx
            .update(|cx| {
                let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: None,
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    move |_, cx| cx.new(|_| Artwork { name, shortcut }),
                )
            })
            .await
            .unwrap();
        capture(
            cx,
            handle.into(),
            width,
            height,
            &output.join(format!("{name}.png")),
        )
        .await;
    }
}

impl Render for Artwork {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let body = match self.name {
            "rucon-banner" => banner(self.shortcut),
            "architecture" => diagram(
                "Workspace dependencies",
                [
                    (
                        "rucon",
                        "GPUI desktop and overlay",
                        "Windows tray and shortcuts",
                        "Uses all three libraries",
                    ),
                    (
                        "rucon-riot",
                        "Live session and history",
                        "Riot requests and caches",
                        "Uses core and storage",
                    ),
                    (
                        "rucon-core",
                        "Match and player types",
                        "Stats and overlay rules",
                        "No workspace dependencies",
                    ),
                    (
                        "rucon-storage",
                        "Atomic file replacement",
                        "Windows rename retries",
                        "No workspace dependencies",
                    ),
                ],
                "Both the desktop and the Riot adapter use the same file writer.",
                false,
            ),
            "data-flow" => diagram(
                "From game events to the roster",
                [
                    (
                        "Riot Client",
                        "Local WebSocket events",
                        "Periodic presence checks",
                        "Phase, queue and score",
                    ),
                    (
                        "LiveSession",
                        "Confirm the match ID",
                        "Queue player lookups",
                        "Publish available rows",
                    ),
                    (
                        "Mailbox",
                        "Keep the newest snapshot",
                        "Skip identical updates",
                        "Wake the UI on change",
                    ),
                    (
                        "AppStore",
                        "Update the shared tracker",
                        "Reuse unchanged rows",
                        "Desktop and overlay",
                    ),
                ],
                "Worker results update the roster as they arrive. A score change alone reuses the player rows.",
                true,
            ),
            "career-pipeline" => diagram(
                "How recent stats load",
                [
                    (
                        "Player lookups",
                        "Resolve visible names",
                        "Queue ranks and RR",
                        "Share season metadata",
                    ),
                    (
                        "Match lists",
                        "Select the career queue",
                        "Request recent match IDs",
                        "Up to five per player",
                    ),
                    (
                        "Match details",
                        "Reuse cached summaries",
                        "Share requests with history",
                        "Live lookups go first",
                    ),
                    (
                        "Player stats",
                        "Aggregate eligible games",
                        "Show partial results",
                        "Retry missing records",
                    ),
                ],
                "Rank and recent stats load independently. Match detail requests respect pacing and server cooldowns.",
                true,
            ),
            _ => unreachable!(),
        };
        div()
            .size_full()
            .bg(rgb(BG_APP))
            .font_family("Segoe UI")
            .child(body)
    }
}

fn banner(shortcut: &'static str) -> Div {
    let icon = Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/icon.png"
        ))
        .to_vec(),
    ));
    let title = row()
        .gap(px(22.))
        .child(bold("RUCON", 64., TEXT_PRIMARY))
        .child(div().w(px(2.)).h(px(40.)).bg(rgb(BORDER_DIVIDER)))
        .child(bold("VALORANT", 25., TEXT_SECONDARY));
    let key = row()
        .gap(px(12.))
        .mt(px(20.))
        .child(
            bold(shortcut, 17., ACCENT_MINT)
                .px(px(12.))
                .py(px(5.))
                .bg(rgb(ROW_LOCAL))
                .border_1()
                .border_color(rgb(BORDER_ALLY))
                .rounded(px(6.)),
        )
        .child(label("Default overlay shortcut", 17., TEXT_SECONDARY));
    row()
        .size_full()
        .pl(px(28.))
        .pr(px(40.))
        .border_t_2()
        .border_color(rgb(ACCENT_RED))
        .child(img(icon).size(px(146.)).mr(px(18.)))
        .child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .flex_1()
                .child(title)
                .child(label(
                    "Live rosters, match history and an in-game overlay for Windows",
                    21.,
                    TEXT_PRIMARY,
                ))
                .child(key),
        )
        .child(vectors::radar())
}

type Panel = (&'static str, &'static str, &'static str, &'static str);
fn diagram(title: &'static str, panels: [Panel; 4], footer: &'static str, ordered: bool) -> Div {
    let mut flow = row().w_full().justify_between();
    for (index, (title, first, second, detail)) in panels.into_iter().enumerate() {
        if ordered && index > 0 {
            flow = flow.child(bold("→", 24., TEXT_MUTED));
        }
        let accent = [ACCENT_MINT, ACCENT_GOLD, 0x70dcea, 0xb59aff][index];
        flow = flow.child(
            div()
                .flex()
                .flex_col()
                .w(px(257.))
                .h(px(190.))
                .bg(rgb(BG_SURFACE))
                .border_t_2()
                .border_color(rgb(accent))
                .p(px(20.))
                .child(bold(title, 22., accent).mb(px(16.)))
                .child(label(first, 16., TEXT_PRIMARY))
                .child(label(second, 16., TEXT_PRIMARY).mt(px(4.)))
                .child(
                    div()
                        .mt_auto()
                        .border_t_1()
                        .border_color(rgb(BORDER_DIVIDER))
                        .pt(px(12.))
                        .child(label(detail, 15., TEXT_SECONDARY)),
                ),
        );
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .p(px(40.))
        .justify_between()
        .child(
            row()
                .gap(px(10.))
                .child(vectors::brand_mark())
                .child(bold("RUCON", 18., TEXT_PRIMARY))
                .child(label(" /   Engineering", 16., TEXT_SECONDARY)),
        )
        .child(bold(title, 34., TEXT_PRIMARY))
        .child(flow)
        .child(label(footer, 19., TEXT_SECONDARY))
}
