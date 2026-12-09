//! Laptop backlight under Linux (`/sys/class/backlight`): device choice, value parsing and the
//! percent <-> raw mapping. Pure file and number logic on a directory the caller names, so the
//! tests run on every system against a fake sysfs in a temp dir and never touch a real panel.
//! The D-Bus write (logind) lives in `linux.rs`; [`write_raw`] only fixes the order and the error
//! text of "logind first, sysfs as fallback".
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
use super::{Read, native_value, percentage};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

/// The kernel's backlight class directory.
pub(crate) const SYSFS_ROOT: &str = "/sys/class/backlight";
/// Re-read interval of a visible panel (same as the Windows backend).
const STALE_AFTER: Duration = Duration::from_secs(30);

/// `type` of a backlight device. The derived order is the preference: a firmware interface
/// (`acpi_video`, vendor WMI) knows the real panel best, then a platform driver, then the raw
/// hardware register (`intel_backlight`, `amdgpu_bl0`), which is what most desktops end up with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Firmware,
    Platform,
    Raw,
}
impl Kind {
    /// Unknown or missing `type` counts as the least preferred kind, the device stays usable.
    fn parse(text: &str) -> Self {
        match text.trim() {
            "firmware" => Self::Firmware,
            "platform" => Self::Platform,
            _ => Self::Raw,
        }
    }
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Firmware => "firmware",
            Self::Platform => "platform",
            Self::Raw => "raw",
        }
    }
}

/// One usable backlight device: `max_brightness` and a current value were readable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Backlight {
    /// Directory name below the class directory, also the name logind expects.
    pub name: String,
    pub kind: Kind,
    pub max: u32,
    dir: PathBuf,
}
impl Backlight {
    pub(crate) fn id(&self) -> String {
        format!("backlight:{}", self.name)
    }
    /// Current raw value. `actual_brightness` is what the hardware reports and may differ from the
    /// last requested `brightness`; drivers without it fall back to `brightness`.
    pub(crate) fn read(&self) -> io::Result<u32> {
        let value = read_number(&self.dir.join("actual_brightness"))
            .or_else(|_| read_number(&self.dir.join("brightness")))?;
        Ok(value.min(self.max))
    }
    pub(crate) fn percent(&self) -> io::Result<u8> {
        self.read().map(|raw| percent_of(self.max, raw))
    }
    /// Direct write; only works where the user may write the file. No file is created.
    pub(crate) fn write_sysfs(&self, raw: u32) -> io::Result<()> {
        use io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(self.dir.join("brightness"))?;
        file.write_all(raw.to_string().as_bytes())
    }
}

fn read_number(path: &Path) -> io::Result<u32> {
    let text = fs::read_to_string(path)?;
    parse_value(&text).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "keine Zahl"))
}
/// A sysfs value: one decimal number and a newline.
pub(crate) fn parse_value(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

fn open(dir: &Path) -> Option<Backlight> {
    let name = dir.file_name()?.to_str()?.to_owned();
    let max = read_number(&dir.join("max_brightness")).ok()?;
    if max == 0 {
        return None;
    }
    let kind = fs::read_to_string(dir.join("type")).map_or(Kind::Raw, |t| Kind::parse(&t));
    let device = Backlight {
        name,
        kind,
        max,
        dir: dir.to_owned(),
    };
    device.read().ok()?;
    Some(device)
}

/// All usable devices below `root`, best first: firmware before platform before raw, equal kinds
/// by name so the choice does not depend on directory order. A missing directory (no backlight,
/// not Linux, no permission) is an empty list.
pub(crate) fn scan(root: &Path) -> Vec<Backlight> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<Backlight> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| open(&entry.path()))
        .collect();
    found.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    found
}

/// Percent (0..=100) to the raw value. Never 0: many panels go fully dark at raw 0, and a dark
/// panel without a way to see the slider is worse than the dimmest step.
pub(crate) fn raw_for_percent(max: u32, percent: u8) -> u32 {
    native_value(0, max, percent).clamp(1.min(max), max)
}
pub(crate) fn percent_of(max: u32, raw: u32) -> u8 {
    percentage(0, max, raw)
}

/// Whether a refresh reads the value from the device (panel hidden: never).
pub(crate) fn due_for_read(read: Read, since_last: Duration) -> bool {
    match read {
        Read::Skip => false,
        Read::IfStale => since_last >= STALE_AFTER,
        Read::Now => true,
    }
}

/// logind first (works for the logged-in user without any rule), the sysfs file as the fallback
/// for systems without logind where the file happens to be writable. Both failures are reported.
pub(crate) fn write_raw(
    logind: impl FnOnce() -> Result<(), String>,
    sysfs: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let Err(first) = logind() else {
        return Ok(());
    };
    sysfs().map_err(|second| {
        format!("Helligkeit konnte nicht gesetzt werden (logind: {first}; sysfs: {second})")
    })
}

/// Panel row text.
pub(crate) fn row_status(device: &Backlight) -> String {
    format!("Interner Bildschirm (Backlight, {})", device.kind.label())
}
pub(crate) fn row_name(device: &Backlight) -> String {
    format!("Interner Bildschirm ({})", device.name)
}
/// Snapshot status when no device was found.
pub(crate) const NO_BACKLIGHT: &str =
    "Kein Backlight gefunden: unter Linux sind nur interne Laptop-Bildschirme regelbar";

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Fake `/sys/class/backlight`; only files in this temp dir are ever written.
    struct Sysfs(tempfile::TempDir);
    impl Sysfs {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }
        fn add(&self, name: &str, kind: Option<&str>, max: &str, cur: &str) -> PathBuf {
            let dir = self.0.path().join(name);
            fs::create_dir(&dir).unwrap();
            if let Some(kind) = kind {
                fs::write(dir.join("type"), format!("{kind}\n")).unwrap();
            }
            fs::write(dir.join("max_brightness"), format!("{max}\n")).unwrap();
            fs::write(dir.join("brightness"), format!("{cur}\n")).unwrap();
            dir
        }
        fn names(&self) -> Vec<String> {
            scan(self.0.path()).into_iter().map(|b| b.name).collect()
        }
    }

    #[test]
    fn firmware_beats_platform_beats_raw_whatever_the_name() {
        let s = Sysfs::new();
        s.add("a_raw", Some("raw"), "100", "1");
        s.add("z_firmware", Some("firmware"), "100", "1");
        s.add("m_platform", Some("platform"), "100", "1");
        assert_eq!(s.names(), ["z_firmware", "m_platform", "a_raw"]);
    }
    #[test]
    fn equal_kinds_are_ordered_by_name() {
        let s = Sysfs::new();
        s.add("b", Some("raw"), "100", "1");
        s.add("a", Some("raw"), "100", "1");
        assert_eq!(s.names(), ["a", "b"]);
    }
    #[test]
    fn missing_or_unknown_type_is_raw() {
        let s = Sysfs::new();
        s.add("none", None, "100", "1");
        s.add("odd", Some("banana"), "100", "1");
        s.add("plat", Some("platform"), "100", "1");
        assert_eq!(s.names(), ["plat", "none", "odd"]);
        assert!(scan(s.0.path()).iter().skip(1).all(|b| b.kind == Kind::Raw));
    }
    #[test]
    fn unusable_devices_are_skipped() {
        let s = Sysfs::new();
        s.add("zero_max", Some("raw"), "0", "0");
        s.add("garbage_max", Some("raw"), "lots", "1");
        s.add("garbage_value", Some("raw"), "100", "x");
        fs::create_dir(s.0.path().join("empty")).unwrap();
        fs::write(s.0.path().join("stray_file"), "1").unwrap();
        s.add("good", Some("raw"), "100", "7");
        assert_eq!(s.names(), ["good"]);
    }
    #[test]
    fn no_backlight_is_an_empty_list_not_an_error() {
        let s = Sysfs::new();
        assert!(scan(s.0.path()).is_empty());
        assert!(scan(&s.0.path().join("does-not-exist")).is_empty());
    }
    #[test]
    fn read_prefers_actual_brightness_and_clamps() {
        let s = Sysfs::new();
        let dir = s.add("bl", Some("raw"), "200", "50");
        let device = &scan(s.0.path())[0];
        assert_eq!(device.read().unwrap(), 50);
        fs::write(dir.join("actual_brightness"), "80\n").unwrap();
        assert_eq!(device.read().unwrap(), 80);
        assert_eq!(device.percent().unwrap(), 40);
        fs::write(dir.join("actual_brightness"), "9999\n").unwrap();
        assert_eq!(device.read().unwrap(), 200);
        // A broken actual_brightness falls back to brightness.
        fs::write(dir.join("actual_brightness"), "??\n").unwrap();
        assert_eq!(device.read().unwrap(), 50);
    }
    #[test]
    fn sysfs_write_replaces_the_value_and_creates_nothing() {
        let s = Sysfs::new();
        let dir = s.add("bl", Some("raw"), "100000", "100000");
        let device = scan(s.0.path()).remove(0);
        device.write_sysfs(42).unwrap();
        assert_eq!(fs::read_to_string(dir.join("brightness")).unwrap(), "42");
        // Device gone: an error, and no file is created in its place.
        fs::remove_file(dir.join("brightness")).unwrap();
        assert!(device.write_sysfs(1).is_err());
        assert!(!dir.join("brightness").exists());
    }
    #[test]
    fn values_parse_like_sysfs_prints_them() {
        assert_eq!(parse_value("120\n"), Some(120));
        assert_eq!(parse_value(" 7 "), Some(7));
        assert_eq!(parse_value(""), None);
        assert_eq!(parse_value("-1"), None);
        assert_eq!(parse_value("1.5"), None);
    }
    #[test]
    fn percent_maps_to_the_raw_range_and_back() {
        assert_eq!(raw_for_percent(255, 100), 255);
        assert_eq!(raw_for_percent(255, 50), 128);
        assert_eq!(raw_for_percent(96000, 25), 24000);
        assert_eq!(percent_of(96000, 24000), 25);
        assert_eq!(percent_of(255, 255), 100);
        assert_eq!(percent_of(255, 0), 0);
        // Values above 100 % cannot overshoot.
        assert_eq!(raw_for_percent(255, 250), 255);
    }
    #[test]
    fn lowest_step_is_never_off() {
        assert_eq!(raw_for_percent(255, 0), 1);
        assert_eq!(raw_for_percent(96000, 0), 1);
        // A coarse panel with a single step stays on it.
        assert_eq!(raw_for_percent(1, 0), 1);
        assert_eq!(raw_for_percent(1, 100), 1);
        assert_eq!(percent_of(255, raw_for_percent(255, 0)), 0);
    }
    #[test]
    fn round_trip_stays_within_one_percent() {
        for max in [7, 15, 100, 255, 937, 96000] {
            for p in 1..=100u8 {
                let back = percent_of(max, raw_for_percent(max, p));
                assert!(
                    back.abs_diff(p) <= (100 / max.min(100)) as u8 + 1,
                    "{max} {p}"
                );
            }
        }
    }
    #[test]
    fn reads_only_when_visible_and_stale() {
        let s = Duration::from_secs;
        assert!(!due_for_read(Read::Skip, s(999)));
        assert!(!due_for_read(Read::IfStale, s(29)));
        assert!(due_for_read(Read::IfStale, s(30)));
        assert!(due_for_read(Read::Now, s(0)));
    }
    #[test]
    fn logind_success_skips_sysfs() {
        let r = write_raw(|| Ok(()), || panic!("sysfs must not be written"));
        assert_eq!(r, Ok(()));
    }
    #[test]
    fn sysfs_is_the_fallback_when_logind_fails() {
        let called = Cell::new(false);
        let r = write_raw(
            || Err("kein Bus".into()),
            || {
                called.set(true);
                Ok(())
            },
        );
        assert_eq!((r, called.get()), (Ok(()), true));
    }
    #[test]
    fn both_failures_are_reported() {
        let e = write_raw(
            || Err("kein Bus".into()),
            || Err("Zugriff verweigert".into()),
        )
        .unwrap_err();
        assert!(
            e.contains("kein Bus") && e.contains("Zugriff verweigert"),
            "{e}"
        );
    }
    #[test]
    fn row_texts_name_the_device() {
        let s = Sysfs::new();
        s.add("intel_backlight", Some("raw"), "100", "1");
        let d = scan(s.0.path()).remove(0);
        assert_eq!(d.id(), "backlight:intel_backlight");
        assert_eq!(row_name(&d), "Interner Bildschirm (intel_backlight)");
        assert_eq!(row_status(&d), "Interner Bildschirm (Backlight, raw)");
    }
}
