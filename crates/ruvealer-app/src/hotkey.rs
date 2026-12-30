//! System-wide overlay toggle hotkey backed by Win32 `RegisterHotKey` (`WM_HOTKEY`).
//!
//! Uses only standard OS hotkey registration (no keyboard hooks or process interaction).
//! Dynamically registers the shortcut only when VALORANT is in Windowed Fullscreen
//! and unregisters it whenever VALORANT switches to FullScreen or Windowed.

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};

const CANDIDATES: &[(Modifiers, Code, &str)] = &[
    (Modifiers::ALT, Code::KeyR, "Alt+R"),
    (Modifiers::ALT, Code::KeyT, "Alt+T"),
    (
        Modifiers::ALT.union(Modifiers::SHIFT),
        Code::KeyR,
        "Alt+Shift+R",
    ),
    (Modifiers::empty(), Code::F9, "F9"),
];

/// Owns the OS hotkey manager on the GPUI main thread and dynamically registers
/// or unregisters the shortcut as VALORANT's display mode changes.
pub(crate) struct GlobalHotkey {
    manager: GlobalHotKeyManager,
    active: Option<(HotKey, &'static str)>,
}

impl GlobalHotkey {
    /// Initializes the OS hotkey manager without registering a shortcut yet.
    pub(crate) fn new() -> Option<Self> {
        let manager = GlobalHotKeyManager::new().ok()?;
        Some(Self {
            manager,
            active: None,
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

    pub(crate) fn label(&self) -> Option<&'static str> {
        self.active.map(|(_, label)| label)
    }
}

/// Blocks on the global hotkey channel until any registered shortcut is pressed.
/// Returns `None` only if the channel permanently disconnects.
pub(crate) fn wait_for_press() -> Option<u32> {
    let receiver = GlobalHotKeyEvent::receiver();
    while let Ok(event) = receiver.recv() {
        if event.state() == HotKeyState::Pressed {
            return Some(event.id());
        }
    }
    None
}
