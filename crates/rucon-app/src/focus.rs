//! Read-only Windows foreground focus detection for VALORANT (`VALORANTUnrealWindow` / `UnrealWindow`)
//! and Rucon's own borderless overlay popup.
//!
//! Queries only public USER32 window metadata (`GetForegroundWindow`,
//! `GetClassName`, `GetWindowText`, `GetWindowThreadProcessId`, `MonitorFromWindow`)
//! via `winsafe` — never opens a handle to the VALORANT process or installs OS hooks.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForegroundTarget {
    Valorant(Option<u64>),
    RuconOverlay,
    Other,
}

pub(crate) fn classify_window(
    class: &str,
    title: &str,
    pid: u32,
    self_pid: u32,
    display_id: Option<u64>,
) -> ForegroundTarget {
    if (class.eq_ignore_ascii_case("VALORANTUnrealWindow")
        || class.eq_ignore_ascii_case("UnrealWindow"))
        && title.trim().eq_ignore_ascii_case("VALORANT")
    {
        return ForegroundTarget::Valorant(display_id);
    }
    // Rucon's GPUI windows use class `"Zed::Window"`. The main window has title
    // `"Rucon"`, while the borderless overlay popup has no titlebar (`title == ""`).
    // Checking the window class ensures helper windows such as `tray_icon_app`
    // are never misclassified as the overlay.
    if pid == self_pid
        && class.eq_ignore_ascii_case("Zed::Window")
        && !title.trim().eq_ignore_ascii_case("Rucon")
    {
        return ForegroundTarget::RuconOverlay;
    }
    ForegroundTarget::Other
}

#[cfg(windows)]
pub(crate) fn foreground_target() -> ForegroundTarget {
    use winsafe::{HWND, co};

    let Some(hwnd) = HWND::GetForegroundWindow() else {
        return ForegroundTarget::Other;
    };
    let class = hwnd.GetClassName().unwrap_or_default();
    let title = hwnd.GetWindowText().unwrap_or_default();
    let (_, pid) = hwnd.GetWindowThreadProcessId();
    let monitor = hwnd.MonitorFromWindow(co::MONITOR::DEFAULTTONEAREST);
    let display_id = (!monitor.ptr().is_null()).then_some(monitor.ptr() as usize as u64);
    classify_window(&class, &title, pid, std::process::id(), display_id)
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
            classify_window("VALORANTUnrealWindow", "VALORANT  ", 42, 100, Some(77)),
            ForegroundTarget::Valorant(Some(77))
        );
        assert_eq!(
            classify_window("UnrealWindow", "VALORANT  ", 42, 100, Some(88)),
            ForegroundTarget::Valorant(Some(88))
        );
        // Browser tabs or other Unreal games must never trigger VALORANT focus.
        assert_eq!(
            classify_window("Chrome_WidgetWin_1", "VALORANT - Twitch", 42, 100, Some(77)),
            ForegroundTarget::Other
        );
        assert_eq!(
            classify_window("UnrealWindow", "Fortnite  ", 42, 100, Some(77)),
            ForegroundTarget::Other
        );
        // Own borderless overlay vs own main window and hidden tray window.
        assert_eq!(
            classify_window("Zed::Window", "", 100, 100, None),
            ForegroundTarget::RuconOverlay
        );
        assert_eq!(
            classify_window("Zed::Window", "Rucon", 100, 100, None),
            ForegroundTarget::Other
        );
        assert_eq!(
            classify_window("tray_icon_app", "", 100, 100, None),
            ForegroundTarget::Other
        );
    }
}
