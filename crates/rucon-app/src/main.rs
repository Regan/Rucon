#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod hotkey;
mod ui;

use gpui::{prelude::*, *};
use rucon_core::Tracker;
use rucon_riot::RiotSource;
use ui::{AppStore, TrackerWindow, layout};

fn main() {
    let (events, commands, _runtime) = RiotSource::start();
    let tracker = Tracker::default();
    let initial_height = layout::window_height(&tracker);

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let store = cx.new(move |cx| AppStore::new(tracker, events, commands, cx));
            let bounds =
                Bounds::centered(None, size(px(layout::WINDOW_WIDTH), px(initial_height)), cx);
            cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("Rucon".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(
                        px(layout::MIN_WINDOW_WIDTH),
                        px(layout::MIN_WINDOW_HEIGHT),
                    )),
                    ..Default::default()
                },
                move |window, cx| {
                    cx.new(move |cx| TrackerWindow::new(store, initial_height as u32, window, cx))
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
