#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod fs_atomic;
mod hotkey;
mod instance;
mod settings;
mod signal;
mod tray;
mod ui;

use gpui::{prelude::*, *};
use instance::AcquireResult;
use rucon_core::Tracker;
use rucon_riot::RiotSource;
use settings::SettingsStore;
use ui::AppStore;

fn main() {
    let _instance = match instance::acquire(tray::request_open) {
        AcquireResult::Primary(guard) => guard,
        AcquireResult::AlreadyRunning => return,
    };
    let settings_store = SettingsStore::from_env();
    let (events, commands, _runtime) = RiotSource::start();
    let tracker = Tracker::default();

    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            let store =
                cx.new(move |cx| AppStore::new(tracker, events, commands, settings_store, cx));
            let quit_store = store.clone();
            cx.on_app_quit(move |cx| {
                quit_store.update(cx, AppStore::on_app_quit);
                std::future::ready(())
            })
            .detach();
            store.update(cx, AppStore::show_main_window);
            cx.activate(true);
        });
}
