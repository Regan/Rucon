mod art;
mod components;
mod portraits;
mod roster;
mod shell;
mod table;
mod theme;

use gpui::{prelude::*, *};
use ruvealer_core::{MatchSource, Phase, Tracker};
use std::time::Duration;
use theme::{BG, MID};

const UI_POLL: Duration = Duration::from_millis(250);

fn phase_height(phase: Phase) -> f32 {
    match phase {
        Phase::Waiting => 500.,
        Phase::Select => 564.,
        Phase::Live => 724.,
    }
}

pub(crate) struct TrackerWindow {
    tracker: Tracker,
    sized_phase: Phase,
    // Dropping the window cancels the timer and stops future polls.
    _polling: Task<()>,
}

impl TrackerWindow {
    pub(crate) fn new(
        tracker: Tracker,
        mut source: impl MatchSource + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let sized_phase = tracker.game().phase;
        // Network IO runs on the source's own thread; polling only drains a channel.
        let polling = cx.spawn(async move |this, cx| {
            loop {
                let update = source.poll();
                let alive = this.update(cx, |window, cx| {
                    if let Some(update) = update
                        && window.tracker.receive(update)
                    {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(UI_POLL).await;
            }
        });
        Self {
            tracker,
            sized_phase,
            _polling: polling,
        }
    }
}

impl Render for TrackerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phase = self.tracker.game().phase;
        if phase != self.sized_phase {
            self.sized_phase = phase;
            if !window.is_maximized() && !window.is_fullscreen() {
                let width = window.viewport_size().width;
                window.resize(size(width, px(phase_height(phase))));
            }
        }
        let content = if phase == Phase::Waiting {
            self.waiting()
        } else {
            self.roster(cx)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(MID))
            .font_family("Segoe UI")
            .text_size(px(14.))
            .child(self.header())
            .child(
                div()
                    .id("main")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}
