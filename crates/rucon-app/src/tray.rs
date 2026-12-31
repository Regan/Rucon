//! Windows system tray icon and context menu for background close-to-tray operation.

use crate::signal::EventQueue;
use std::sync::{Arc, OnceLock};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

const TRAY_ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tray_icon.rgba"));
const TRAY_ICON_SIDE: u32 = 32;

const MENU_WINDOW: &str = "window";
const MENU_OVERLAY: &str = "overlay";
const MENU_AUTO_OVERLAY: &str = "auto-overlay";
const MENU_QUIT: &str = "quit";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayAction {
    OpenOrFocus,
    ToggleWindow,
    ToggleOverlay,
    ToggleAutoOverlay,
    Quit,
}

fn signal() -> &'static EventQueue<TrayAction> {
    static SIGNAL: OnceLock<EventQueue<TrayAction>> = OnceLock::new();
    SIGNAL.get_or_init(EventQueue::new)
}

/// Signals the running instance to open or focus its main window (e.g. on relaunch).
pub(crate) fn request_open() {
    signal().push(TrayAction::OpenOrFocus);
}

fn install_handlers() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                signal().push(TrayAction::OpenOrFocus);
            }
        }));
        MenuEvent::set_event_handler(Some(Arc::new(|event: MenuEvent| {
            if let Some(action) = action_for_menu_id(event.id()) {
                signal().push(action);
            }
        })));
    });
}

fn action_for_menu_id(id: &MenuId) -> Option<TrayAction> {
    match id.0.as_str() {
        MENU_WINDOW => Some(TrayAction::ToggleWindow),
        MENU_OVERLAY => Some(TrayAction::ToggleOverlay),
        MENU_AUTO_OVERLAY => Some(TrayAction::ToggleAutoOverlay),
        MENU_QUIT => Some(TrayAction::Quit),
        _ => None,
    }
}

pub(crate) fn overlay_menu_label(
    overlay_armed: bool,
    overlay_supported: bool,
    overlay_connected: bool,
    overlay_focused: bool,
    hotkey: Option<&str>,
) -> String {
    if !overlay_supported {
        return "Overlay Disabled (Windowed Fullscreen Required)".into();
    }
    if !overlay_connected {
        return "Overlay (Start VALORANT)".into();
    }
    let verb = if overlay_armed {
        "Hide Overlay"
    } else if overlay_focused {
        "Show Overlay"
    } else {
        "Show Overlay on Focus"
    };
    match hotkey {
        Some(hk) => format!("{verb} ({hk})"),
        None => verb.into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TraySnapshot {
    pub(crate) main_open: bool,
    pub(crate) overlay_armed: bool,
    pub(crate) overlay_supported: bool,
    pub(crate) overlay_connected: bool,
    pub(crate) overlay_focused: bool,
    pub(crate) auto_enabled: bool,
    pub(crate) hotkey: Option<&'static str>,
    pub(crate) status: &'static str,
}

/// Owns the Windows notification-area icon and updates menu item labels on state changes.
pub(crate) struct TrayController {
    icon: TrayIcon,
    window_item: MenuItem,
    overlay_item: MenuItem,
    auto_item: CheckMenuItem,
    last: Option<TraySnapshot>,
    tooltip_synced: bool,
}

impl TrayController {
    pub(crate) fn new(auto_enabled: bool) -> Option<Self> {
        install_handlers();
        let icon_img =
            Icon::from_rgba(TRAY_ICON_RGBA.to_vec(), TRAY_ICON_SIDE, TRAY_ICON_SIDE).ok()?;

        let window_item = MenuItem::with_id(MENU_WINDOW, "Hide to Tray", true, None);
        let overlay_item = MenuItem::with_id(MENU_OVERLAY, "Overlay (Start VALORANT)", false, None);
        let auto_item = CheckMenuItem::with_id(
            MENU_AUTO_OVERLAY,
            "Auto-show Overlay",
            true,
            auto_enabled,
            None,
        );
        let quit_item = MenuItem::with_id(MENU_QUIT, "Quit Rucon", true, None);

        let menu = Menu::new();
        menu.append(&window_item).ok()?;
        menu.append(&overlay_item).ok()?;
        menu.append(&auto_item).ok()?;
        menu.append(&PredefinedMenuItem::separator()).ok()?;
        menu.append(&quit_item).ok()?;

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Rucon — VALORANT Match Tracker")
            .with_icon(icon_img)
            .with_menu_on_left_click(false)
            .build()
            .ok()?;

        Some(Self {
            icon,
            window_item,
            overlay_item,
            auto_item,
            last: None,
            tooltip_synced: false,
        })
    }

    pub(crate) fn sync(&mut self, next: TraySnapshot) {
        if self.last == Some(next) && self.tooltip_synced {
            return;
        }
        let prev = self.last;
        if prev.is_none_or(|p| p.main_open != next.main_open) {
            self.window_item.set_text(if next.main_open {
                "Hide to Tray"
            } else {
                "Open Rucon"
            });
        }
        let can_toggle = next.overlay_supported && next.overlay_connected;
        if prev.is_none_or(|p| (p.overlay_supported && p.overlay_connected) != can_toggle) {
            self.overlay_item.set_enabled(can_toggle);
        }
        if prev.is_none_or(|p| {
            p.overlay_armed != next.overlay_armed
                || p.overlay_supported != next.overlay_supported
                || p.overlay_connected != next.overlay_connected
                || p.overlay_focused != next.overlay_focused
                || p.hotkey != next.hotkey
        }) {
            self.overlay_item.set_text(overlay_menu_label(
                next.overlay_armed,
                next.overlay_supported,
                next.overlay_connected,
                next.overlay_focused,
                next.hotkey,
            ));
        }
        if prev.is_none_or(|p| p.auto_enabled != next.auto_enabled) {
            self.auto_item.set_checked(next.auto_enabled);
        }
        if !self.tooltip_synced || prev.is_none_or(|p| p.status != next.status) {
            self.tooltip_synced = self
                .icon
                .set_tooltip(Some(format!("Rucon — {}", next.status)))
                .is_ok();
        }
        self.last = Some(next);
    }
}

/// Asynchronously awaits the next tray icon click or context-menu action without pinning a thread.
pub(crate) async fn next_action() -> TrayAction {
    signal().next().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_labels_reflect_overlay_and_hotkey_state() {
        assert_eq!(
            overlay_menu_label(false, true, true, true, Some("Alt+T")),
            "Show Overlay (Alt+T)"
        );
        assert_eq!(
            overlay_menu_label(false, true, true, false, Some("Alt+T")),
            "Show Overlay on Focus (Alt+T)"
        );
        assert_eq!(
            overlay_menu_label(true, true, true, false, Some("Alt+T")),
            "Hide Overlay (Alt+T)"
        );
        assert_eq!(
            overlay_menu_label(false, true, true, true, None),
            "Show Overlay"
        );
        assert_eq!(
            overlay_menu_label(false, true, false, false, Some("Alt+T")),
            "Overlay (Start VALORANT)"
        );
        assert_eq!(
            overlay_menu_label(false, false, true, true, Some("Alt+T")),
            "Overlay Disabled (Windowed Fullscreen Required)"
        );
        assert_eq!(
            action_for_menu_id(&MenuId::new(MENU_QUIT)),
            Some(TrayAction::Quit)
        );
        assert_eq!(action_for_menu_id(&MenuId::new("unknown")), None);
    }

    #[test]
    fn embedded_tray_icon_rgba_matches_expected_dimensions() {
        assert_eq!(
            TRAY_ICON_RGBA.len(),
            (TRAY_ICON_SIDE * TRAY_ICON_SIDE * 4) as usize
        );
    }
}
