//! Root GPUI window coordinating background polling, auto-sizing, and view dispatch.

use crate::ui::{
    theme::{colors, layout},
    views,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, MatchSource, Phase, Tab, Tracker};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const UI_POLL_INTERVAL: Duration = Duration::from_millis(250);

pub(crate) struct TrackerWindow {
    pub(super) tracker: Tracker,
    sized_view: (Tab, Phase),
    history_trigger: Arc<AtomicBool>,
    // Dropping the window cancels the async poll task.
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
                cx.background_executor().timer(UI_POLL_INTERVAL).await;
            }
        });

        Self {
            tracker,
            sized_view,
            history_trigger,
            _polling: polling,
        }
    }

    pub(super) fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        self.tracker.dispatch(action);
        cx.notify();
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
                window.resize(size(width, px(layout::window_height(view.0, view.1))));
            }
        }

        let content = match view.0 {
            Tab::Live => {
                if view.1 == Phase::Waiting {
                    views::waiting::render(&self.tracker)
                } else {
                    views::roster::render(&self.tracker, cx)
                }
            }
            Tab::History => views::history::render(&self.tracker, cx),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(colors::BG_APP))
            .text_color(rgb(colors::TEXT_SECONDARY))
            .font_family("Segoe UI")
            .text_size(px(14.))
            .child(views::header::render(&self.tracker, cx))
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
