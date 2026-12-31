//! System-wide overlay toggle hotkey backed by Win32 `RegisterHotKey` (`WM_HOTKEY`).
//!
//! Uses only standard OS hotkey registration (no keyboard hooks or process interaction).
//! Dynamically registers the shortcut only when VALORANT is in Windowed Fullscreen
//! and unregisters it whenever VALORANT switches to Fullscreen or Windowed.

use crate::signal::EventQueue;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::sync::OnceLock;

const CANDIDATES: &[(Modifiers, Code, &str)] = &[
    (Modifiers::ALT, Code::KeyT, "Alt+T"),
    (Modifiers::ALT, Code::KeyR, "Alt+R"),
    (
        Modifiers::ALT.union(Modifiers::SHIFT),
        Code::KeyT,
        "Alt+Shift+T",
    ),
    (Modifiers::empty(), Code::F9, "F9"),
];

fn signal() -> &'static EventQueue<u32> {
    static SIGNAL: OnceLock<EventQueue<u32>> = OnceLock::new();
    SIGNAL.get_or_init(EventQueue::new)
}

fn install_handler() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                signal().push(event.id());
            }
        }));
    });
}

/// Owns the OS hotkey manager on the GPUI main thread and dynamically registers
/// or unregisters the shortcut as VALORANT's connection, focus, and display mode change.
pub(crate) struct GlobalHotkey {
    manager: GlobalHotKeyManager,
    active: Option<(HotKey, &'static str)>,
    last_label: &'static str,
}

impl GlobalHotkey {
    /// Initializes the OS hotkey manager without registering a shortcut yet.
    pub(crate) fn new() -> Option<Self> {
        install_handler();
        let manager = GlobalHotKeyManager::new().ok()?;
        Some(Self {
            manager,
            active: None,
            last_label: CANDIDATES[0].2,
        })
    }

    /// Registers or unregisters the OS global hotkey, returning `true` if registration state changed.
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> bool {
        if enabled {
            if self.active.is_some() {
                return false;
            }
            for &(mods, code, label) in CANDIDATES {
                let modifiers = (!mods.is_empty()).then_some(mods);
                let hotkey = HotKey::new(modifiers, code);
                if self.manager.register(hotkey).is_ok() {
                    self.active = Some((hotkey, label));
                    self.last_label = label;
                    return true;
                }
            }
            false
        } else if let Some((hotkey, _)) = self.active.take() {
            let _ = self.manager.unregister(hotkey);
            true
        } else {
            false
        }
    }

    pub(crate) fn active_id(&self) -> Option<u32> {
        self.active.map(|(hk, _)| hk.id())
    }

    /// Returns the currently registered shortcut, or the last known/preferred shortcut
    /// label so the header button keeps showing e.g. `Overlay (Alt+T)` while tabbed out.
    pub(crate) fn label(&self) -> &'static str {
        self.active.map_or(self.last_label, |(_, label)| label)
    }

    pub(crate) fn is_registered(&self) -> bool {
        self.active.is_some()
    }
}

/// Asynchronously awaits the next global hotkey press without pinning a worker thread.
pub(crate) async fn next_press() -> u32 {
    signal().next().await
}
