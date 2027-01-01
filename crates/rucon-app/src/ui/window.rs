//! Root GPUI window observing `AppStore` for dynamic auto-sizing and view dispatch.

use crate::{
    assets::vectors,
    ui::{
        components::{bold, label, resize_height_if_needed, row, scrollbar, tooltip_view},
        store::AppStore,
        theme::{colors, layout},
        views,
    },
};
use gpui::{prelude::*, *};
use rucon_core::{Action, DisplayMode, Phase, Tab, Tracker};

pub(crate) struct TrackerWindow {
    store: Entity<AppStore>,
    sized_height: u32,
    rendered_key: (u64, bool, bool, bool, bool, bool, Option<&'static str>),
    last_main_view: (Tab, Option<String>),
    main_scroll: ScrollHandle,
    history_scroll: ScrollHandle,
    _keys: Subscription,
}

impl TrackerWindow {
    pub(crate) fn new(
        store: Entity<AppStore>,
        initial_height: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let rendered_key = store.read(cx).main_key();
        cx.observe_in(&store, window, move |this, entity, window, cx| {
            let next = entity.read(cx).main_key();
            if this.rendered_key != next && window.is_visible() {
                cx.notify();
            }
        })
        .detach();
        // The store continues to receive updates while minimized. Catch up on restore.
        cx.observe_window_visibility(window, |this, visibility, _, cx| {
            if visibility.is_visible() && this.rendered_key != this.store.read(cx).main_key() {
                cx.notify();
            }
        })
        .detach();
        // When the desktop window becomes active, immediately clear VALORANT focus
        // (eliminating the 150ms poll lag) and apply any deferred height resize.
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.store.update(cx, |s, cx| s.on_game_focus(false, cx));
                let target = layout::window_height(this.tracker(cx));
                resize_height_if_needed(
                    window,
                    cx,
                    &mut this.sized_height,
                    target,
                    layout::MIN_WINDOW_HEIGHT,
                );
            }
        })
        .detach();
        let close_store = store.clone();
        window.on_window_should_close(cx, move |_, cx| {
            close_store.update(cx, AppStore::on_main_window_closed);
            true
        });
        let my_handle = window.window_handle();
        let key_store = store.clone();
        let _keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == my_handle
                && event.keystroke.key == "escape"
                && !event.keystroke.modifiers.modified()
                && key_store.read(cx).tracker().selected_match().is_some()
            {
                key_store.update(cx, |s, cx| s.dispatch(Action::CloseMatch, cx));
                cx.stop_propagation();
            }
        });
        let initial_view = {
            let tracker = store.read(cx).tracker();
            (tracker.tab(), tracker.selected_match().map(str::to_owned))
        };
        Self {
            store,
            sized_height: initial_height,
            rendered_key,
            last_main_view: initial_view,
            main_scroll: ScrollHandle::new(),
            history_scroll: ScrollHandle::new(),
            _keys,
        }
    }

    pub(super) fn tracker<'a>(&self, cx: &'a App) -> &'a Tracker {
        self.store.read(cx).tracker()
    }

    pub(super) fn dispatch(&self, action: Action, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| s.dispatch(action, cx));
    }

    pub(super) fn request_history(&self, cx: &App) {
        self.store.read(cx).request_history();
    }

    pub(super) fn toggle_overlay(&self, cx: &mut Context<Self>) {
        self.store.update(cx, AppStore::toggle_overlay);
    }

    pub(super) fn install_update(&self, cx: &mut Context<Self>) {
        self.store.update(cx, AppStore::install_update);
    }

    pub(super) fn toggle_auto_overlay(&self, cx: &mut Context<Self>) {
        self.store.update(cx, AppStore::toggle_auto_overlay);
    }
}

impl Render for TrackerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        self.rendered_key = store.main_key();
        let tracker = store.tracker();
        if self.last_main_view.0 != tracker.tab()
            || self.last_main_view.1.as_deref() != tracker.selected_match()
        {
            self.last_main_view = (tracker.tab(), tracker.selected_match().map(str::to_owned));
            self.main_scroll.set_offset(point(px(0.), px(0.)));
        }
        // Only call Win32 `SetWindowPos` while this desktop window is active so background
        // phase updates or `Alt+T` overlay dismissals never raise Rucon over VALORANT.
        if window.is_window_active() {
            resize_height_if_needed(
                window,
                cx,
                &mut self.sized_height,
                layout::window_height(tracker),
                layout::MIN_WINDOW_HEIGHT,
            );
        }

        let content = match tracker.tab() {
            Tab::Live => {
                if tracker.game().phase == Phase::Waiting {
                    views::waiting::render(tracker)
                } else {
                    views::roster::render(tracker)
                }
            }
            Tab::History => views::history::render(tracker, &self.history_scroll, cx),
        };

        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(colors::BG_APP))
            .text_color(rgb(colors::TEXT_SECONDARY))
            .font_family("Segoe UI")
            .text_size(px(14.))
            .child(views::header::render(store, cx));

        if tracker.show_display_warning() {
            root = root.child(display_mode_advice_banner(tracker.display_mode(), cx));
        }

        let self_scrolling_history = tracker.tab() == Tab::History
            && tracker.selected_match().is_none()
            && !tracker.history().entries().is_empty();

        if self_scrolling_history {
            root.child(
                div()
                    .id("main")
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(content),
            )
        } else {
            let main_scroll = self.main_scroll.clone();
            root.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("main")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&main_scroll)
                            .child(content),
                    )
                    .child(scrollbar::render("main-scrollbar", main_scroll)),
            )
        }
    }
}

fn display_mode_advice_banner(mode: DisplayMode, cx: &Context<TrackerWindow>) -> Div {
    let message = format!(
        "VALORANT is in {} mode. Choose Windowed Fullscreen in Settings → Video → General → Display Mode.",
        mode.label()
    );
    row()
        .h(px(layout::BANNER_HEIGHT))
        .flex_shrink_0()
        .px(px(24.))
        .gap(px(10.))
        .bg(rgb(colors::WARN_BG))
        .border_b_1()
        .border_color(rgb(colors::WARN_BORDER))
        .child(
            div()
                .size(px(7.))
                .rounded_full()
                .bg(rgb(colors::ACCENT_GOLD)),
        )
        .child(bold("Overlay disabled", 12., colors::ACCENT_GOLD))
        .child(
            label(message, 12., colors::TEXT_PRIMARY)
                .flex_1()
                .min_w_0()
                .truncate(),
        )
        .child(
            row()
                .id("dismiss-display-warning")
                .role(Role::Button)
                .aria_label("Dismiss overlay warning")
                .focusable()
                .tab_index(0)
                .size(px(26.))
                .flex_shrink_0()
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .border_color(rgba(0x0000_0000))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(colors::WARN_BORDER)))
                .focus_visible(|s| {
                    s.border_color(rgb(colors::ACCENT_MINT))
                        .bg(rgb(colors::WARN_BORDER))
                })
                .tooltip(|_, cx| {
                    tooltip_view(
                        "Dismiss warning",
                        "Hide this message until the display mode changes.",
                        cx,
                    )
                })
                .on_click(cx.listener(|window, _, _, cx| {
                    window.dispatch(Action::DismissDisplayWarning, cx);
                }))
                .child(vectors::close_icon(11., colors::ACCENT_GOLD)),
        )
}
