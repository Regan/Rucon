//! Windows system tray icon and context menu for background close-to-tray operation.

use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    task::{Context, Poll, Waker},
};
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

#[derive(Default)]
struct TraySignal {
    queue: VecDeque<TrayAction>,
    waker: Option<Waker>,
}

fn signal() -> &'static Mutex<TraySignal> {
    static SIGNAL: OnceLock<Mutex<TraySignal>> = OnceLock::new();
    SIGNAL.get_or_init(|| Mutex::new(TraySignal::default()))
}

fn push_action(action: TrayAction) {
    let mut state = signal().lock().unwrap_or_else(PoisonError::into_inner);
    state.queue.push_back(action);
    if let Some(waker) = state.waker.take() {
        waker.wake();
    }
}

/// Signals the running instance to open or focus its main window (e.g. on relaunch).
pub(crate) fn request_open() {
    push_action(TrayAction::OpenOrFocus);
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
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                push_action(TrayAction::OpenOrFocus);
            }
        }));
        MenuEvent::set_event_handler(Some(Arc::new(|event: MenuEvent| {
            if let Some(action) = action_for_menu_id(event.id()) {
                push_action(action);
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
    overlay_visible: bool,
    overlay_supported: bool,
    hotkey: Option<&str>,
) -> String {
    if !overlay_supported {
        return "Overlay Disabled (Windowed Fullscreen Required)".into();
    }
    let verb = if overlay_visible {
        "Hide Overlay"
    } else {
        "Show Overlay"
    };
    match hotkey {
        Some(hk) => format!("{verb} ({hk})"),
        None => verb.into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TraySnapshot {
    pub(crate) main_open: bool,
    pub(crate) overlay_visible: bool,
    pub(crate) overlay_supported: bool,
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
}

impl TrayController {
    pub(crate) fn new(auto_enabled: bool) -> Option<Self> {
        install_handlers();
        let icon_img =
            Icon::from_rgba(TRAY_ICON_RGBA.to_vec(), TRAY_ICON_SIDE, TRAY_ICON_SIDE).ok()?;

        let window_item = MenuItem::with_id(MENU_WINDOW, "Hide to Tray", true, None);
        let overlay_item = MenuItem::with_id(MENU_OVERLAY, "Show Overlay", true, None);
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
        })
    }

    pub(crate) fn sync(&mut self, next: TraySnapshot) {
        if self.last == Some(next) {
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
        if prev.is_none_or(|p| p.overlay_supported != next.overlay_supported) {
            self.overlay_item.set_enabled(next.overlay_supported);
        }
        if prev.is_none_or(|p| {
            p.overlay_visible != next.overlay_visible
                || p.overlay_supported != next.overlay_supported
                || p.hotkey != next.hotkey
        }) {
            self.overlay_item.set_text(overlay_menu_label(
                next.overlay_visible,
                next.overlay_supported,
                next.hotkey,
            ));
        }
        if prev.is_none_or(|p| p.auto_enabled != next.auto_enabled) {
            self.auto_item.set_checked(next.auto_enabled);
        }
        if prev.is_none_or(|p| p.status != next.status) {
            let _ = self
                .icon
                .set_tooltip(Some(format!("Rucon — {}", next.status)));
        }
        self.last = Some(next);
    }
}

struct NextAction;

impl Future for NextAction {
    type Output = TrayAction;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = signal().lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(action) = state.queue.pop_front() {
            Poll::Ready(action)
        } else {
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

/// Asynchronously awaits the next tray icon click or context-menu action without pinning a thread.
pub(crate) async fn next_action() -> TrayAction {
    NextAction.await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_labels_reflect_overlay_and_hotkey_state() {
        assert_eq!(
            overlay_menu_label(false, true, Some("Alt+R")),
            "Show Overlay (Alt+R)"
        );
        assert_eq!(
            overlay_menu_label(true, true, Some("Alt+T")),
            "Hide Overlay (Alt+T)"
        );
        assert_eq!(overlay_menu_label(false, true, None), "Show Overlay");
        assert_eq!(
            overlay_menu_label(false, false, Some("Alt+R")),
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
