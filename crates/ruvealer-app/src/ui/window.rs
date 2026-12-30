//! Root GPUI window coordinating background polling, dynamic auto-sizing, and view dispatch.

use crate::ui::{
    theme::{colors, layout},
    views,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, MatchSource, Phase, Tab, Tracker};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

const UI_POLL_INTERVAL: Duration = Duration::from_millis(250);

enum SourceRequest {
    RefreshHistory,
    HydrateMatchRanks(String),
}

pub(crate) struct TrackerWindow {
    pub(super) tracker: Tracker,
    sized_height: u32,
    requests: Arc<Mutex<VecDeque<SourceRequest>>>,
    // Dropping the window cancels the async poll task.
    _polling: Task<()>,
}

impl TrackerWindow {
    pub(crate) fn new(
        tracker: Tracker,
        mut source: impl MatchSource + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let sized_height = layout::window_height(&tracker) as u32;
        let requests = Arc::new(Mutex::new(VecDeque::new()));
        let queue = requests.clone();

        let polling = cx.spawn(async move |this, cx| {
            loop {
                while let Some(req) = queue.lock().unwrap().pop_front() {
                    match req {
                        SourceRequest::RefreshHistory => source.request_history(),
                        SourceRequest::HydrateMatchRanks(id) => source.request_match_ranks(&id),
                    }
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
            sized_height,
            requests,
            _polling: polling,
        }
    }

    pub(super) fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        if let Action::OpenMatch(ref match_id) = action {
            self.requests
                .lock()
                .unwrap()
                .push_back(SourceRequest::HydrateMatchRanks(match_id.clone()));
        }
        self.tracker.dispatch(action);
        cx.notify();
    }

    pub(super) fn request_history(&self) {
        self.requests
            .lock()
            .unwrap()
            .push_back(SourceRequest::RefreshHistory);
    }
}

impl Render for TrackerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let target_height = layout::window_height(&self.tracker);
        let key = target_height as u32;
        if key != self.sized_height {
            self.sized_height = key;
            if !window.is_maximized() && !window.is_fullscreen() {
                let width = window.viewport_size().width;
                window.resize(size(width, px(target_height)));
            }
        }

        let content = match self.tracker.tab() {
            Tab::Live => {
                if self.tracker.game().phase == Phase::Waiting {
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
