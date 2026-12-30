#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use gpui::{prelude::*, *};
use ruvealer_core::{Preview, Tracker};
use ruvealer_local::LocalMatchSource;
use ui::TrackerWindow;

fn main() {
    let preview = match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(|arg| arg.to_str())
    {
        Some("--preview") => Some(Preview::Live),
        Some("--select") => Some(Preview::Select),
        _ => None,
    };
    let source = LocalMatchSource::local();
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(980.), px(720.)), cx);
            cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("Ruvealer".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(830.), px(490.))),
                    ..Default::default()
                },
                move |_, cx| {
                    cx.new(move |cx| TrackerWindow::new(Tracker::new(preview), source, cx))
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
