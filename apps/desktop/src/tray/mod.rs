//! Tray icon: the platform backend (`windows`, `linux`, `stub`) plus the event type they share.

/// What the tray asks the application to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Left click / keyboard activation: open or close the popup.
    Toggle,
    /// Context menu "Öffnen".
    Open,
    /// Context menu "Einstellungen": open the popup on the settings tab.
    Settings,
    /// Context menu entry "Mit Windows starten" (`platform::UI.tray_autostart`): flip the
    /// autostart setting.
    ToggleAutostart,
    /// Context menu "Beenden".
    Quit,
    /// User clicked the balloon/toast (`NIN_BALLOONUSERCLICK`).
    NotificationClicked,
    /// System resumed from standby/hibernate: timers must be re-checked immediately.
    Resumed,
    /// Monitor hotplug, resolution or layout change (`WM_DISPLAYCHANGE` / `DBT_DEVNODES_CHANGED`).
    DisplayChange,
}

// Shared helpers of the tray backends; the Linux tray will use them, until then only Windows does.
// (Now both do; only systems without a tray backend leave them unused.)
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
/// Text of a panic payload (`&str` or `String`, else a placeholder).
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unbekannte Panik".into())
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
/// Runs `f`, logs a panic instead of unwinding. Returns false if it panicked.
fn guarded(f: impl FnOnce()) -> bool {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(()) => true,
        Err(payload) => {
            log::error!(
                "Panik im Tray-Handler abgefangen: {}",
                panic_message(&*payload)
            );
            false
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
/// `p` inside `a` (right/bottom exclusive).
fn contains(a: &crate::platform::Area, p: (i32, i32)) -> bool {
    p.0 >= a.left && p.0 < a.right && p.1 >= a.top && p.1 < a.bottom
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{TrayHost, icon_rect, is_foreground, notify, tray_pressed};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{TrayHost, icon_rect, is_foreground, notification_clicked, notify, tray_pressed};
// Pure and without D-Bus, so the tests of these also run on the Windows host.
#[cfg(any(target_os = "linux", test))]
mod linux_bridge;
#[cfg(any(target_os = "linux", test))]
mod linux_icon;
#[cfg(any(target_os = "linux", test))]
mod linux_menu;
#[cfg(target_os = "linux")]
mod linux_resume;
#[cfg(not(any(windows, target_os = "linux")))]
mod stub;
#[cfg(not(any(windows, target_os = "linux")))]
pub use stub::{TrayHost, icon_rect, is_foreground, notify, tray_pressed};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contains_is_half_open() {
        let a = crate::platform::Area {
            left: 10,
            top: 20,
            right: 30,
            bottom: 40,
        };
        assert!(contains(&a, (10, 20)));
        assert!(contains(&a, (29, 39)));
        assert!(!contains(&a, (30, 20)));
        assert!(!contains(&a, (10, 40)));
        assert!(!contains(&a, (9, 25)));
    }
    #[test]
    fn guarded_catches_panics_with_message() {
        assert!(guarded(|| {}));
        assert!(!guarded(|| panic!("kaputt {}", 1)));
        assert!(!guarded(|| panic!("statisch")));
        let p = std::panic::catch_unwind(|| panic!("abc")).unwrap_err();
        assert_eq!(panic_message(&*p), "abc");
        let p = std::panic::catch_unwind(|| panic!("n={}", 3)).unwrap_err();
        assert_eq!(panic_message(&*p), "n=3");
        let p = std::panic::catch_unwind(|| std::panic::panic_any(5u8)).unwrap_err();
        assert_eq!(panic_message(&*p), "unbekannte Panik");
    }
}
