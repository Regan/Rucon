mod art;
mod components;
mod portraits;
mod roster;
mod shell;
mod table;
mod theme;

use gpui::{prelude::*, *};
use ruvealer_core::{Action, MatchSource, Panel, Tracker};
use theme::{BG, MID};

pub(crate) struct TrackerWindow {
    tracker: Tracker,
    // Dropping the window cancels the timer and stops future polls.
    _polling: Task<()>,
}

impl TrackerWindow {
    pub(crate) fn new(
        tracker: Tracker,
        mut source: impl MatchSource + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let polling = cx.spawn(async move |this, cx| {
            loop {
                // Only one poll can be in flight. File IO and parsing stay off the UI thread.
                let (next, update) = cx
                    .background_executor()
                    .spawn(async move {
                        let result = source.poll();
                        (source, result)
                    })
                    .await;
                source = next;

                let Ok(delay) = this.update(cx, |window, cx| {
                    if let Some(update) = update
                        && window.tracker.receive(update)
                    {
                        cx.notify();
                    }
                    window.tracker.poll_interval()
                }) else {
                    break;
                };
                cx.background_executor().timer(delay).await;
            }
        });
        Self {
            tracker,
            _polling: polling,
        }
    }

    fn on_action(
        cx: &Context<Self>,
        action: Action,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |window, _, _, cx| {
            window.tracker.dispatch(action);
            cx.notify();
        })
    }
}

impl Render for TrackerWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.tracker.panel() {
            Panel::Waiting => Self::waiting(),
            Panel::Roster => self.roster(cx),
            Panel::Modes => self.picker(cx),
            Panel::Help => Self::help(cx),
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
            .child(self.footer(cx))
    }
}
