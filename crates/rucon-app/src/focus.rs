//! Read-only Windows foreground focus detection for VALORANT (`UnrealWindow`)
//! and Rucon's own borderless overlay popup.
//!
//! Queries only public USER32 window metadata (`GetForegroundWindow`,
//! `GetClassName`, `GetWindowText`, `GetWindowThreadProcessId`) via `winsafe`
//! — never opens a handle to the VALORANT process or installs OS hooks.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForegroundTarget {
    Valorant,
    RuconOverlay,
    Other,
}

pub(crate) fn classify_window(
    class: &str,
    title: &str,
    pid: u32,
    self_pid: u32,
) -> ForegroundTarget {
    if class.eq_ignore_ascii_case("UnrealWindow") && title.trim().eq_ignore_ascii_case("VALORANT") {
        return ForegroundTarget::Valorant;
    }
    // Rucon's main window has title `"Rucon"`, while the borderless overlay
    // popup has no titlebar (`title == ""`). Treating our active overlay as
    // focused keeps dragging or clicking inside the overlay smooth.
    if pid == self_pid && !title.trim().eq_ignore_ascii_case("Rucon") {
        return ForegroundTarget::RuconOverlay;
    }
    ForegroundTarget::Other
}

#[cfg(windows)]
pub(crate) fn foreground_target() -> ForegroundTarget {
    use winsafe::HWND;

    let Some(hwnd) = HWND::GetForegroundWindow() else {
        return ForegroundTarget::Other;
    };
    let class = hwnd.GetClassName().unwrap_or_default();
    let title = hwnd.GetWindowText().unwrap_or_default();
    let (_, pid) = hwnd.GetWindowThreadProcessId();
    classify_window(&class, &title, pid, std::process::id())
}

#[cfg(not(windows))]
pub(crate) fn foreground_target() -> ForegroundTarget {
    ForegroundTarget::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_valorant_overlay_and_other_windows_accurately() {
        assert_eq!(
            classify_window("UnrealWindow", "VALORANT  ", 42, 100),
            ForegroundTarget::Valorant
        );
        // Browser tabs or other Unreal games must never trigger VALORANT focus.
        assert_eq!(
            classify_window("Chrome_WidgetWin_1", "VALORANT - Twitch", 42, 100),
            ForegroundTarget::Other
        );
        assert_eq!(
            classify_window("UnrealWindow", "Fortnite  ", 42, 100),
            ForegroundTarget::Other
        );
        // Own borderless overlay vs own main window.
        assert_eq!(
            classify_window("Zed::Window", "", 100, 100),
            ForegroundTarget::RuconOverlay
        );
        assert_eq!(
            classify_window("Zed::Window", "Rucon", 100, 100),
            ForegroundTarget::Other
        );
    }
}
