mod art;
mod components;
mod history;
mod portraits;
mod roster;
mod shell;
mod table;
mod theme;

use gpui::{prelude::*, *};
use ruvealer_core::{MatchSource, Phase, Tab, Tracker};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use theme::{BG, MID};

const UI_POLL: Duration = Duration::from_millis(250);

fn view_height(tab: Tab, phase: Phase) -> f32 {
    match (tab, phase) {
        (Tab::History, _) => 724.,
        (Tab::Live, Phase::Waiting) => 500.,
        (Tab::Live, Phase::Select) => 564.,
        (Tab::Live, Phase::Live) => 724.,
    }
}

pub(crate) struct TrackerWindow {
    tracker: Tracker,
    sized_view: (Tab, Phase),
    history_trigger: Arc<AtomicBool>,
    // Dropping the window cancels the timer and stops future polls.
    _polling: Task<()>,
}

impl TrackerWindow {
    pub(crate) fn new(
        tracker: Tracker,
        mut source: impl MatchSource + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let sized_view = (tracker.tab(), tracker.game().phase);
        let history_trigger = Arc::new(AtomicBool::new(false));
        let trigger = history_trigger.clone();
        // Network IO runs on the source's own thread; polling only drains a channel.
        let polling = cx.spawn(async move |this, cx| {
            loop {
                if trigger.swap(false, Ordering::SeqCst) {
                    source.request_history();
                }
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
            sized_view,
            history_trigger,
            _polling: polling,
        }
    }

    pub(super) fn request_history(&self) {
        self.history_trigger.store(true, Ordering::SeqCst);
    }
}

impl Render for TrackerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = (self.tracker.tab(), self.tracker.game().phase);
        if view != self.sized_view {
            self.sized_view = view;
            if !window.is_maximized() && !window.is_fullscreen() {
                let width = window.viewport_size().width;
                window.resize(size(width, px(view_height(view.0, view.1))));
            }
        }
        let content = match view.0 {
            Tab::Live => {
                if view.1 == Phase::Waiting {
                    self.waiting()
                } else {
                    self.roster(cx)
                }
            }
            Tab::History => self.history(cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(MID))
            .font_family("Segoe UI")
            .text_size(px(14.))
            .child(self.header(cx))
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
