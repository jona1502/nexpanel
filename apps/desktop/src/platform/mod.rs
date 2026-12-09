#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
pub fn popup_position(a: Area, c: (i32, i32), s: (i32, i32)) -> (i32, i32) {
    (
        (c.0 - s.0 / 2).clamp(a.left, (a.right - s.0).max(a.left)),
        (c.1 - s.1 - 8).clamp(a.top, (a.bottom - s.1).max(a.top)),
    )
}
#[derive(Debug)]
pub struct PopupBounds {
    pub position: (i32, i32),
    pub physical_size: (u32, u32),
    pub logical_size: (f64, f64),
}
/// Where the popup attaches: the tray icon's rectangle, or a bare point (cursor fallback).
#[derive(Clone, Copy, Debug)]
pub enum Anchor {
    Icon(Area),
    Point((i32, i32)),
}
impl Anchor {
    pub fn center(self) -> (i32, i32) {
        match self {
            Anchor::Icon(i) => ((i.left + i.right) / 2, (i.top + i.bottom) / 2),
            Anchor::Point(p) => p,
        }
    }
}
/// Places the popup next to the icon on the side facing the work area. The taskbar edge follows
/// from where the icon lies relative to `work`; an icon inside the work area (overflow flyout,
/// auto-hidden taskbar) gets the popup above it. The result is clamped into `inset`.
pub fn icon_popup_position(work: Area, inset: Area, icon: Area, s: (i32, i32)) -> (i32, i32) {
    const GAP: i32 = 8;
    let (cx, cy) = Anchor::Icon(icon).center();
    let (x, y) = if icon.right <= work.left {
        (icon.right + GAP, cy - s.1 / 2)
    } else if icon.left >= work.right {
        (icon.left - s.0 - GAP, cy - s.1 / 2)
    } else if icon.bottom <= work.top {
        (cx - s.0 / 2, icon.bottom + GAP)
    } else {
        (cx - s.0 / 2, icon.top - s.1 - GAP)
    };
    (
        x.clamp(inset.left, (inset.right - s.0).max(inset.left)),
        y.clamp(inset.top, (inset.bottom - s.1).max(inset.top)),
    )
}
pub fn popup_bounds(area: Area, cursor: (i32, i32), scale: f64) -> PopupBounds {
    popup_bounds_at(area, Anchor::Point(cursor), scale)
}
pub fn popup_bounds_at(area: Area, anchor: Anchor, scale: f64) -> PopupBounds {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let width = area.right.saturating_sub(area.left).max(1);
    let height = area.bottom.saturating_sub(area.top).max(1);
    let margin_x = if width > 16 { 8 } else { 0 };
    let margin_y = if height > 16 { 8 } else { 0 };
    let inset = Area {
        left: area.left + margin_x,
        top: area.top + margin_y,
        right: area.right - margin_x,
        bottom: area.bottom - margin_y,
    };
    let size = (
        ((392.0 * scale).round() as i32).clamp(1, width - margin_x * 2) as u32,
        ((440.0 * scale).round() as i32).clamp(1, height - margin_y * 2) as u32,
    );
    let size_i = (size.0 as i32, size.1 as i32);
    let position = match anchor {
        Anchor::Point(p) => popup_position(inset, p, size_i),
        Anchor::Icon(icon) => icon_popup_position(area, inset, icon, size_i),
    };
    PopupBounds {
        position,
        physical_size: size,
        logical_size: (size.0 as f64 / scale, size.1 as f64 / scale),
    }
}
/// Tray icon sizes shipped in `assets/tray-<px>.png`. 48 and 64 px were first scaled up from the 32 px
/// original; now they are rendered from the vector source (`packaging/linux/icons/hicolor/scalable`,
/// `scripts/gen-linux-icons.py --tray`). They serve high-DPI trays, where a bigger bitmap
/// beats letting the host stretch a small one.
pub const TRAY_ICON_SIZES: [u32; 6] = [16, 20, 24, 32, 48, 64];
/// The embedded `assets/tray-<px>.png`, same order as [`TRAY_ICON_SIZES`].
pub const TRAY_ICON_PNGS: [(u32, &[u8]); 6] = [
    (16, include_bytes!("../../assets/tray-16.png")),
    (20, include_bytes!("../../assets/tray-20.png")),
    (24, include_bytes!("../../assets/tray-24.png")),
    (32, include_bytes!("../../assets/tray-32.png")),
    (48, include_bytes!("../../assets/tray-48.png")),
    (64, include_bytes!("../../assets/tray-64.png")),
];
/// Pick the shipped tray icon size closest to the system small-icon size
/// (`16 * dpi / 96` px); ties go to the larger icon, above 64 px the largest.
pub fn pick_icon_size(dpi: u32) -> u32 {
    pick_icon_px((16 * dpi.max(1) + 48) / 96)
}

/// Shipped tray icon size closest to `wanted` px (e.g. `SM_CXSMICON`); ties go to the larger.
pub fn pick_icon_px(wanted: u32) -> u32 {
    TRAY_ICON_SIZES
        .into_iter()
        .min_by_key(|s| (s.abs_diff(wanted), u32::MAX - s))
        .unwrap_or(32)
}

/// Wording and font of the UI that depend on the operating system. The Windows values are the
/// defaults in `ui/platform.slint`; every window gets the active set at startup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiStrings {
    /// Label of the autostart switch.
    pub autostart: &'static str,
    /// Label of the autostart entry in the tray menu.
    pub tray_autostart: &'static str,
    /// Operating system in the version line of the settings tab.
    pub os_name: &'static str,
    /// Hint below the display list.
    pub brightness_hint: &'static str,
    /// Name of the Windows/Super key in hotkey labels.
    pub super_key: &'static str,
    /// UI font; empty selects the system's default font.
    pub font_family: &'static str,
    /// Subtitle of the NexSearch autostart command.
    pub autostart_command: &'static str,
    /// Extra (lowercase) search words of the NexSearch autostart command.
    pub autostart_aliases: &'static [&'static str],
    /// What may own a hotkey, for the "already taken" hint of the settings tab.
    pub hotkey_owner: &'static str,
    /// The in-app updater exists on this system (settings card and background worker).
    pub updater: bool,
}
impl UiStrings {
    pub const WINDOWS: Self = Self {
        autostart: "Mit Windows starten (im Tray)",
        tray_autostart: "Mit Windows starten",
        os_name: "Windows 11",
        brightness_hint: "Ohne DDC/CI oder interne Windows-Helligkeit bleibt ein Display sichtbar, aber nicht regelbar.",
        super_key: "Win",
        font_family: "Segoe UI",
        autostart_command: "Toggle start with Windows",
        autostart_aliases: &["start with windows", "windows-start"],
        hotkey_owner: "anderes Programm oder Systemfunktion, z. B. PowerToys Run",
        updater: true,
    };
    /// Segoe UI is not installed on Linux; the system font avoids a fallback lookup per run.
    pub const LINUX: Self = Self {
        autostart: "Bei der Anmeldung starten (im Tray)",
        tray_autostart: "Bei der Anmeldung starten",
        os_name: "Linux",
        brightness_hint: "Unter Linux ist nur das interne Backlight (Laptop) regelbar; externe Monitore folgen später.",
        super_key: "Super",
        font_family: "",
        autostart_command: "Toggle start at login",
        autostart_aliases: &["start at login", "login-start"],
        hotkey_owner: "anderes Programm oder Tastenkürzel des Desktops",
        updater: false,
    };
    /// Neutral wording for systems without a backend.
    pub const GENERIC: Self = Self {
        autostart: "Bei der Anmeldung starten (im Tray)",
        tray_autostart: "Bei der Anmeldung starten",
        os_name: "unbekanntes System",
        brightness_hint: "Ohne Helligkeitssteuerung bleibt ein Display sichtbar, aber nicht regelbar.",
        super_key: "Super",
        font_family: "",
        autostart_command: "Toggle start at login",
        autostart_aliases: &["start at login", "login-start"],
        hotkey_owner: "anderes Programm oder Tastenkürzel des Desktops",
        updater: false,
    };
}
/// The strings of the system the app was built for.
#[cfg(windows)]
pub const UI: UiStrings = UiStrings::WINDOWS;
#[cfg(target_os = "linux")]
pub const UI: UiStrings = UiStrings::LINUX;
#[cfg(not(any(windows, target_os = "linux")))]
pub const UI: UiStrings = UiStrings::GENERIC;

/// Whether the windows are forced onto the X11 backend: an X server is reachable (`DISPLAY` is
/// set and not empty), which includes XWayland in a Wayland session. Without one the default
/// choice of the windowing library stays.
#[cfg(any(target_os = "linux", test))]
pub fn force_x11(display: Option<&std::ffi::OsStr>) -> bool {
    display.is_some_and(|value| !value.is_empty())
}

/// Effective autostart as the system will handle it at the next logon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartState {
    /// No entry for this exe (missing, empty or pointing elsewhere).
    Off,
    On,
    /// Our entry exists, but the user disabled it in Task Manager.
    DisabledInTaskManager,
}
impl AutostartState {
    pub fn is_on(self) -> bool {
        self == Self::On
    }
}

/// Autostart entry of the current user. `Saved` is whatever the backend needs to put the entry
/// back exactly as it was (the raw Run value on Windows), so a failed settings save can be
/// rolled back.
pub trait Autostart {
    type Saved;
    /// True if the entry exists, points at the running executable and is not switched off.
    fn read() -> std::io::Result<bool>;
    /// Like [`Autostart::read`], but tells apart an entry that the user switched off in the
    /// system's startup manager (Windows Task Manager). Backends without such a state keep the
    /// default.
    fn state() -> std::io::Result<AutostartState> {
        Self::read().map(|on| {
            if on {
                AutostartState::On
            } else {
                AutostartState::Off
            }
        })
    }
    fn write(enabled: bool) -> std::io::Result<()>;
    /// Current raw state, taken before `write` for a later `restore`.
    fn saved() -> std::io::Result<Self::Saved>;
    fn restore(saved: Self::Saved) -> std::io::Result<()>;
}

/// Guard that keeps a second copy of the app from running next to the first one.
pub trait SingleInstance: Sized {
    /// `Ok(None)` means another instance already runs. With `signal_open` it is asked to open
    /// its panel; without it (autostart `--background`) the second instance exits silently.
    fn acquire(signal_open: bool) -> Result<Option<Self>, Box<dyn std::error::Error>>;
    /// True once after a second instance asked this one to open its panel.
    fn open_requested(&self) -> bool;
}

/// User-visible notification. Returns false if it could not be shown.
pub trait Notifier {
    fn notify(title: &str, text: &str) -> bool;
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod linux_instance;
// Pure command lines plus `std::process`; its tests run on every host.
#[cfg(any(target_os = "linux", test))]
mod desktop_tools;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(not(any(windows, target_os = "linux")))]
mod stub;
#[cfg(not(any(windows, target_os = "linux")))]
pub use stub::*;
// Pure and `std`-only, so its tests also run on the Windows host.
#[cfg(any(target_os = "linux", test))]
pub(crate) mod xdg_autostart;
// Arguments of a desktop notification and the click decision; pure.
#[cfg(any(target_os = "linux", test))]
pub(crate) mod notification;
// The D-Bus client behind `SystemNotifier`.
#[cfg(target_os = "linux")]
mod linux_notify;
// Pure loop and `/proc` parsing behind `wait_for_process_exit`.
#[cfg(any(target_os = "linux", test))]
pub(crate) mod process_wait;
// Monitor, pointer and work-area decisions of the X11 placement (NexSearch window and tray
// popup); pure, so the tests run on every host.
#[cfg(any(target_os = "linux", test))]
pub(crate) mod placement;
// X server queries behind the placement (needs the X11 client, so Linux only).
#[cfg(target_os = "linux")]
pub(crate) mod x11;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_strings_differ_per_system_and_name_no_foreign_system() {
        assert_ne!(UiStrings::WINDOWS, UiStrings::LINUX);
        for strings in [UiStrings::LINUX, UiStrings::GENERIC] {
            for text in [
                strings.autostart,
                strings.tray_autostart,
                strings.os_name,
                strings.brightness_hint,
                strings.autostart_command,
                strings.hotkey_owner,
            ] {
                assert!(!text.is_empty());
                assert!(!text.contains("Windows"), "{text}");
            }
            assert!(
                strings
                    .autostart_aliases
                    .iter()
                    .all(|a| !a.contains("windows"))
            );
            assert_eq!(strings.super_key, "Super");
            assert_eq!(strings.font_family, "", "system font instead of Segoe UI");
        }
        assert_eq!(UI.super_key, if cfg!(windows) { "Win" } else { "Super" });
    }

    #[test]
    fn only_windows_ships_an_in_app_updater() {
        assert_eq!(
            [
                UiStrings::WINDOWS.updater,
                UiStrings::LINUX.updater,
                UiStrings::GENERIC.updater
            ],
            [true, false, false]
        );
        assert_eq!(UI.updater, cfg!(windows));
    }

    #[test]
    fn slint_shows_the_updater_card_by_default() {
        let ui: String = include_str!("../../ui/platform.slint")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(ui.contains("updater-available: true;"));
    }

    #[test]
    fn windows_tray_menu_wording_is_unchanged() {
        assert_eq!(UiStrings::WINDOWS.tray_autostart, "Mit Windows starten");
    }

    #[test]
    fn x11_is_forced_only_when_an_x_server_can_be_reached() {
        use std::ffi::OsStr;
        assert!(force_x11(Some(OsStr::new(":0"))));
        assert!(force_x11(Some(OsStr::new("localhost:10.0"))));
        assert!(!force_x11(Some(OsStr::new(""))));
        assert!(!force_x11(None));
    }

    #[test]
    fn slint_defaults_are_the_windows_strings() {
        let ui: String = include_str!("../../ui/platform.slint")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let w = UiStrings::WINDOWS;
        for value in [w.font_family, w.autostart, w.os_name, w.brightness_hint] {
            assert!(ui.contains(&format!("\"{value}\";")), "{value}");
        }
    }
    #[test]
    fn high_dpi_popup_fits_work_area_with_margin() {
        let area = Area {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let bounds = popup_bounds(area, (1900, 1030), 2.0);
        assert!(bounds.logical_size.1 <= 512.0);
        assert_eq!(bounds.logical_size.0, 392.0);
        assert!(bounds.position.0 >= 8 && bounds.position.1 >= 8);
        assert!(bounds.position.0 + bounds.physical_size.0 as i32 <= area.right - 8);
        assert!(bounds.position.1 + bounds.physical_size.1 as i32 <= area.bottom - 8);
    }
    #[test]
    fn popup_bounds_fit_negative_monitor_with_top_taskbar() {
        let area = Area {
            left: -1920,
            top: 64,
            right: 0,
            bottom: 1080,
        };
        let bounds = popup_bounds(area, (-1900, 0), 2.0);
        assert_eq!(bounds.position.0, -1912);
        assert_eq!(bounds.position.1, 72);
        assert!(bounds.position.1 + bounds.physical_size.1 as i32 <= 1072);
        let normal = popup_bounds(area, (-50, 1000), 1.0);
        assert_eq!(normal.logical_size, (392.0, 440.0));
        assert_eq!(normal.physical_size, (392, 440));
    }
    #[test]
    fn clamps_negative_monitor_and_left_taskbar() {
        assert_eq!(
            popup_position(
                Area {
                    left: -1840,
                    top: 0,
                    right: 0,
                    bottom: 1080
                },
                (-1900, 1080),
                (400, 620)
            ),
            (-1840, 452)
        );
    }
    #[test]
    fn respects_top_taskbar_and_small_work_area() {
        assert_eq!(
            popup_position(
                Area {
                    left: 0,
                    top: 48,
                    right: 300,
                    bottom: 500
                },
                (20, 0),
                (392, 440)
            ),
            (0, 48)
        );
    }
    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }
    #[test]
    fn popup_sits_above_icon_for_bottom_taskbar() {
        let work = rect(0, 0, 1920, 1032);
        let icon = rect(1700, 1032, 1724, 1080);
        let b = popup_bounds_at(work, Anchor::Icon(icon), 1.0);
        assert_eq!(b.position, (1516, 1032 - 440 - 8));
        assert!(b.position.0 + 392 <= 1920 - 8, "clamped into work area");
    }
    #[test]
    fn popup_follows_taskbar_edge() {
        let s = (400, 620);
        let work = rect(0, 48, 1920, 1080);
        let inset = rect(8, 56, 1912, 1072);
        let top = icon_popup_position(work, inset, rect(1700, 0, 1724, 48), s);
        assert_eq!(top, (1512, 56));
        let work = rect(60, 0, 1920, 1080);
        let left = icon_popup_position(work, rect(68, 0, 1912, 1072), rect(0, 900, 60, 924), s);
        assert_eq!(left, (68, 452));
        let work = rect(0, 0, 1860, 1080);
        let right =
            icon_popup_position(work, rect(8, 8, 1852, 1072), rect(1860, 900, 1920, 924), s);
        assert_eq!(right, (1452, 452));
    }
    #[test]
    fn icon_inside_work_area_gets_popup_above_it() {
        let work = rect(0, 0, 1920, 1080);
        let inset = rect(8, 8, 1912, 1072);
        let p = icon_popup_position(work, inset, rect(1000, 900, 1024, 924), (400, 620));
        assert_eq!(p, (812, 900 - 620 - 8));
    }
    #[test]
    fn icon_anchor_keeps_negative_monitor_coordinates() {
        let work = rect(-1920, 0, 0, 1032);
        let b = popup_bounds_at(work, Anchor::Icon(rect(-40, 1032, -16, 1080)), 1.0);
        assert_eq!(b.position, (-400, 584));
    }
    #[test]
    fn picks_nearest_tray_icon_size() {
        assert_eq!(pick_icon_size(96), 16);
        assert_eq!(pick_icon_size(120), 20);
        assert_eq!(pick_icon_size(144), 24);
        assert_eq!(pick_icon_size(168), 32);
        assert_eq!(pick_icon_size(192), 32);
        assert_eq!(
            pick_icon_size(240),
            48,
            "tie between 32 and 48 goes to the larger"
        );
        assert_eq!(pick_icon_size(288), 48);
        assert_eq!(pick_icon_size(384), 64);
        assert_eq!(pick_icon_size(480), 64);
        assert_eq!(pick_icon_size(0), 16);
    }
    #[test]
    fn picks_tray_icon_size_for_small_icon_metric() {
        for (metric, want) in [
            (16, 16),
            (20, 20),
            (24, 24),
            (32, 32),
            (40, 48),
            (48, 48),
            (56, 64),
            (64, 64),
            (96, 64),
        ] {
            assert_eq!(pick_icon_px(metric), want, "SM_CXSMICON {metric}");
        }
        assert_eq!(pick_icon_px(22), 24);
    }
    #[test]
    fn embedded_tray_icons_match_their_sizes() {
        assert_eq!(TRAY_ICON_PNGS.map(|(px, _)| px), TRAY_ICON_SIZES);
        for (px, png) in TRAY_ICON_PNGS {
            let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
                .expect("embedded png decodes");
            assert_eq!((image.width(), image.height()), (px, px), "tray-{px}.png");
        }
    }
}
