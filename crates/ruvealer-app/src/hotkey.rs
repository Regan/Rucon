//! System-wide overlay toggle hotkey backed by Win32 `RegisterHotKey` (`WM_HOTKEY`).
//!
//! Uses only standard OS hotkey registration (no keyboard hooks or process interaction).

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

/// Owns the OS hotkey registration for the lifetime of the application.
pub(crate) struct GlobalHotkey {
    _manager: GlobalHotKeyManager,
    id: u32,
    label: &'static str,
}

impl GlobalHotkey {
    /// Registers the first available shortcut on the calling thread's OS event loop.
    pub(crate) fn register_default() -> Option<Self> {
        let manager = GlobalHotKeyManager::new().ok()?;
        for &(mods, code, label) in CANDIDATES {
            let modifiers = (!mods.is_empty()).then_some(mods);
            let hotkey = HotKey::new(modifiers, code);
            if manager.register(hotkey).is_ok() {
                return Some(Self {
                    _manager: manager,
                    id: hotkey.id(),
                    label,
                });
            }
        }
        None
    }

    pub(crate) const fn id(&self) -> u32 {
        self.id
    }

    pub(crate) const fn label(&self) -> &'static str {
        self.label
    }
}

/// Blocks on the global hotkey channel until `target_id` is pressed.
/// Returns `false` only if the channel permanently disconnects.
pub(crate) fn wait_for_press(target_id: u32) -> bool {
    let receiver = GlobalHotKeyEvent::receiver();
    while let Ok(event) = receiver.recv() {
        if event.id() == target_id && event.state() == HotKeyState::Pressed {
            return true;
        }
    }
    false
}
