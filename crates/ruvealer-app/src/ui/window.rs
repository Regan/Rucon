//! Root GPUI window coordinating event-driven updates, dynamic auto-sizing, and view dispatch.

use crate::ui::{
    theme::{colors, layout},
    views,
};
use gpui::{prelude::*, *};
use ruvealer_core::{Action, MatchCommands, MatchEvents, Phase, Tab, Tracker};

pub(crate) struct TrackerWindow {
    pub(super) tracker: Tracker,
    sized_height: u32,
    commands: Box<dyn MatchCommands>,
    // Dropping the window cancels the async event listener task.
    _listening: Task<()>,
}

impl TrackerWindow {
    pub(crate) fn new(
        tracker: Tracker,
        mut events: impl MatchEvents,
        commands: impl MatchCommands,
        cx: &mut Context<Self>,
    ) -> Self {
        let sized_height = layout::window_height(&tracker) as u32;

        let listening = cx.spawn(async move |this, cx| {
            loop {
                let (next_events, update) = cx
                    .background_executor()
                    .spawn(async move {
                        let update = events.next_update();
                        (events, update)
                    })
                    .await;
                events = next_events;
                let Some(update) = update else {
                    break;
                };
                let alive = this.update(cx, |window, cx| {
                    if window.tracker.receive(update) {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        Self {
            tracker,
            sized_height,
            commands: Box::new(commands),
            _listening: listening,
        }
    }

    pub(super) fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        if let Action::OpenMatch(ref match_id) = action {
            self.commands.request_match_ranks(match_id);
        }
        self.tracker.dispatch(action);
        cx.notify();
    }

    pub(super) fn request_history(&self) {
        self.commands.request_history();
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
