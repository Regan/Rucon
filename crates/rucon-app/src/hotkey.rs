//! System-wide overlay toggle hotkey backed by Win32 `RegisterHotKey` (`WM_HOTKEY`).
//!
//! Uses only standard OS hotkey registration (no keyboard hooks or process interaction).
//! Dynamically registers the shortcut only when VALORANT is in Windowed Fullscreen
//! and unregisters it whenever VALORANT switches to Fullscreen or Windowed.

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{Mutex, OnceLock, PoisonError},
    task::{Context, Poll, Waker},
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

#[derive(Default)]
struct HotkeySignal {
    queue: VecDeque<u32>,
    waker: Option<Waker>,
}

fn signal() -> &'static Mutex<HotkeySignal> {
    static SIGNAL: OnceLock<Mutex<HotkeySignal>> = OnceLock::new();
    SIGNAL.get_or_init(|| Mutex::new(HotkeySignal::default()))
}

fn install_handler() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                let mut state = signal().lock().unwrap_or_else(PoisonError::into_inner);
                state.queue.push_back(event.id());
                if let Some(waker) = state.waker.take() {
                    waker.wake();
                }
            }
        }));
    });
}

/// Owns the OS hotkey manager on the GPUI main thread and dynamically registers
/// or unregisters the shortcut as VALORANT's display mode changes.
pub(crate) struct GlobalHotkey {
    manager: GlobalHotKeyManager,
    active: Option<(HotKey, &'static str)>,
}

impl GlobalHotkey {
    /// Initializes the OS hotkey manager without registering a shortcut yet.
    pub(crate) fn new() -> Option<Self> {
        install_handler();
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

struct NextPress;

impl Future for NextPress {
    type Output = u32;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = signal().lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(id) = state.queue.pop_front() {
            Poll::Ready(id)
        } else {
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

/// Asynchronously awaits the next global hotkey press without pinning a worker thread.
pub(crate) async fn next_press() -> u32 {
    NextPress.await
}
