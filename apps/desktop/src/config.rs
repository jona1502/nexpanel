use crate::hotkey::{Hotkey, Key, Modifiers};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
};
/// Accent color. The order of `ALL` is the order in the settings dropdown and the index used by
/// the UI; the first four entries keep their old positions. `Custom` uses `Config::accent_custom`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Blue,
    Purple,
    Green,
    Orange,
    Red,
    Pink,
    Magenta,
    Teal,
    Cyan,
    Yellow,
    Lime,
    Mint,
    Coral,
    Silver,
    Indigo,
    Sand,
    Custom,
}
impl Accent {
    pub const ALL: [Accent; 17] = [
        Self::Blue,
        Self::Purple,
        Self::Green,
        Self::Orange,
        Self::Red,
        Self::Pink,
        Self::Magenta,
        Self::Teal,
        Self::Cyan,
        Self::Yellow,
        Self::Lime,
        Self::Mint,
        Self::Coral,
        Self::Silver,
        Self::Indigo,
        Self::Sand,
        Self::Custom,
    ];
    /// Dropdown index of the custom entry.
    pub const CUSTOM_INDEX: usize = 16;
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|a| *a == self).unwrap_or(0)
    }
    /// Out-of-range indices fall back to the default.
    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }
    /// Preset color; `None` for `Custom`.
    pub fn rgb(self) -> Option<crate::accent::Rgb> {
        Some(match self {
            Self::Blue => [0x80, 0x9c, 0xff],
            Self::Purple => [0xb0, 0x98, 0xff],
            Self::Green => [0x64, 0xd6, 0xa4],
            Self::Orange => [0xff, 0xb5, 0x6b],
            Self::Red => [0xff, 0x7a, 0x7a],
            Self::Pink => [0xff, 0x8e, 0xc7],
            Self::Magenta => [0xe5, 0x7c, 0xf0],
            Self::Teal => [0x4f, 0xd1, 0xc5],
            Self::Cyan => [0x6f, 0xd0, 0xff],
            Self::Yellow => [0xff, 0xd9, 0x66],
            Self::Lime => [0xb5, 0xe0, 0x61],
            Self::Mint => [0x8f, 0xe8, 0xc8],
            Self::Coral => [0xff, 0x9a, 0x7a],
            Self::Silver => [0xc3, 0xc9, 0xd6],
            Self::Indigo => [0x8f, 0x8c, 0xff],
            Self::Sand => [0xe0, 0xc9, 0xa0],
            Self::Custom => return None,
        })
    }
}
/// Global hotkey that opens NexSearch. PowerToys Run and others often own Alt+Space, so there
/// are alternatives; changing it re-registers at runtime. Which choices exist depends on the
/// system ([`ALL`](Self::ALL)); every variant stays readable in a settings file from any system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchHotkey {
    AltSpace,
    CtrlAltSpace,
    WinAltSpace,
    /// Super+Space (Linux default).
    SuperSpace,
    /// Ctrl+Space (Linux alternative).
    CtrlSpace,
}
impl Default for SearchHotkey {
    /// Alt+Space on Windows. Not on Linux: GNOME and KDE use it for the window menu.
    fn default() -> Self {
        Self::ALL[0]
    }
}
impl SearchHotkey {
    /// Choices on Windows, in the order of the settings dropdown (unchanged since 0.2).
    pub const WINDOWS: [SearchHotkey; 3] = [Self::AltSpace, Self::CtrlAltSpace, Self::WinAltSpace];
    /// Choices on Linux; the first one is the default.
    pub const LINUX: [SearchHotkey; 5] = [
        Self::SuperSpace,
        Self::CtrlSpace,
        Self::AltSpace,
        Self::CtrlAltSpace,
        Self::WinAltSpace,
    ];
    /// Order of the entries in the settings dropdown; the first one is the default.
    #[cfg(target_os = "linux")]
    pub const ALL: [SearchHotkey; 5] = Self::LINUX;
    /// Order of the entries in the settings dropdown; the first one is the default.
    #[cfg(not(target_os = "linux"))]
    pub const ALL: [SearchHotkey; 3] = Self::WINDOWS;
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|h| *h == self).unwrap_or(0)
    }
    /// Out-of-range indices fall back to the default.
    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }
    pub fn hotkey(self) -> Hotkey {
        let modifiers = match self {
            Self::AltSpace => Modifiers::ALT,
            Self::CtrlAltSpace => Modifiers::CTRL | Modifiers::ALT,
            Self::WinAltSpace => Modifiers::SUPER | Modifiers::ALT,
            Self::SuperSpace => Modifiers::SUPER,
            Self::CtrlSpace => Modifiers::CTRL,
        };
        Hotkey {
            modifiers,
            key: Key::Space,
        }
    }
}
/// Where the search window opens on the monitor under the cursor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchPosition {
    /// Search bar in the vertical middle of the work area.
    #[default]
    Center,
    /// Close to the top edge of the work area.
    Top,
}
impl SearchPosition {
    pub const ALL: [SearchPosition; 2] = [Self::Center, Self::Top];
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
    pub fn from_index(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or_default()
    }
}
/// Unknown values (typo, newer version) fall back to the default instead of making the whole
/// file unreadable.
fn lenient_enum<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::de::DeserializeOwned,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}
/// Like [`lenient_enum`], and a choice outside [`SearchHotkey::ALL`] (a settings file from the
/// other system) becomes the default.
fn lenient_hotkey<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<SearchHotkey, D::Error> {
    let hotkey: SearchHotkey = lenient_enum(deserializer)?;
    Ok(if SearchHotkey::ALL.contains(&hotkey) {
        hotkey
    } else {
        SearchHotkey::default()
    })
}
/// Valid hex colors are normalized to `#rrggbb`; everything else (also non-strings) becomes None.
fn lenient_hex<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(crate::accent::parse_hex)
        .map(crate::accent::to_hex))
}
fn lenient_u64<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_u64().unwrap_or(0))
}
/// Only a real JSON `true`/`false` counts; everything else becomes `true` (default on).
fn lenient_true<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_bool().unwrap_or(true))
}
/// Number of tabs in the panel; `last_tab` is always below this.
pub const TAB_COUNT: u8 = 5;
/// Any value that is not an integer in `0..TAB_COUNT` (negative, huge, text) becomes 0
/// (Audio) instead of making the whole file unreadable.
fn lenient_tab<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .filter(|n| *n < TAB_COUNT)
        .unwrap_or(0))
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
// Unknown fields are ignored so a downgrade does not block on newer settings files.
#[serde(default)]
pub struct Config {
    /// Unknown names fall back to the default accent.
    #[serde(deserialize_with = "lenient_enum")]
    pub accent: Accent,
    /// Color for `Accent::Custom` as `#rrggbb`; anything that is not a valid hex color is dropped.
    #[serde(deserialize_with = "lenient_hex")]
    pub accent_custom: Option<String>,
    pub animations: bool,
    pub close_on_focus_loss: bool,
    pub linked_displays: bool,
    pub autostart: bool,
    /// Tab that was open when the panel was last closed (0 = Audio).
    #[serde(deserialize_with = "lenient_tab")]
    pub last_tab: u8,
    /// NexSearch (hotkey and search window) is on (default). Off releases the hotkey.
    #[serde(deserialize_with = "lenient_true")]
    pub search_enabled: bool,
    /// Global hotkey for NexSearch (default Alt+Space on Windows, Super+Space on Linux).
    #[serde(deserialize_with = "lenient_hotkey")]
    pub search_hotkey: SearchHotkey,
    /// Where the NexSearch window opens (default: vertically centered).
    #[serde(deserialize_with = "lenient_enum")]
    pub search_position: SearchPosition,
    /// Check for a new release at start and then at most once per 24 h (default on).
    pub auto_update_check: bool,
    /// Unix time (seconds) of the last update check attempt; 0 = never. Anything that is not a
    /// non-negative integer becomes 0.
    #[serde(deserialize_with = "lenient_u64")]
    pub last_update_check: u64,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            accent: Accent::Blue,
            accent_custom: None,
            animations: true,
            close_on_focus_loss: true,
            linked_displays: false,
            autostart: false,
            last_tab: 0,
            search_enabled: true,
            search_hotkey: SearchHotkey::default(),
            search_position: SearchPosition::default(),
            auto_update_check: true,
            last_update_check: 0,
        }
    }
}
impl Config {
    /// All settings are bounded enums or booleans; deserialization validates values.
    pub fn validate(&self) -> io::Result<()> {
        Ok(())
    }
}
/// Resolve on a background worker; no filesystem access occurs here.
#[cfg(windows)]
pub fn default_path() -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA fehlt"))?;
    Ok(PathBuf::from(base).join("NexPanel").join("settings.json"))
}
/// `$XDG_CONFIG_HOME/nexpanel/settings.json`, falling back to `~/.config`.
/// Resolve on a background worker; no filesystem access occurs here.
#[cfg(not(windows))]
pub fn default_path() -> io::Result<PathBuf> {
    xdg_config_path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}
/// Log directory: `%LOCALAPPDATA%\NexPanel\logs` next to `settings.json` on Windows,
/// `$XDG_STATE_HOME/nexpanel/logs` (fallback `~/.local/state`) elsewhere.
pub fn default_log_dir() -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        let settings = default_path()?;
        settings
            .parent()
            .map(|dir| dir.join("logs"))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Einstellungsordner fehlt"))
    }
    #[cfg(not(windows))]
    {
        xdg_state_log_dir(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME"))
    }
}
/// XDG Base Directory spec: a variable that is empty or not an absolute path is ignored.
#[cfg_attr(windows, allow(dead_code))]
fn xdg_base(
    xdg: Option<OsString>,
    home: Option<OsString>,
    fallback: &[&str],
) -> io::Result<PathBuf> {
    let absolute = |value: OsString| {
        let path = PathBuf::from(value);
        path.is_absolute().then_some(path)
    };
    if let Some(dir) = xdg.and_then(absolute) {
        return Ok(dir);
    }
    let mut dir = home.and_then(absolute).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "weder XDG-Verzeichnis noch HOME gesetzt",
        )
    })?;
    dir.extend(fallback);
    Ok(dir)
}
/// `$XDG_CONFIG_HOME` (fallback `~/.config`), the parent of `nexpanel/` and `autostart/`.
#[cfg_attr(windows, allow(dead_code))]
pub fn xdg_config_home(xdg: Option<OsString>, home: Option<OsString>) -> io::Result<PathBuf> {
    xdg_base(xdg, home, &[".config"])
}
/// `$XDG_DATA_HOME` (fallback `~/.local/share`): user data such as `applications/`.
pub fn xdg_data_home(xdg: Option<OsString>, home: Option<OsString>) -> io::Result<PathBuf> {
    xdg_base(xdg, home, &[".local", "share"])
}
/// `$XDG_DATA_DIRS`: the system data directories in priority order. Entries that are not
/// absolute paths are ignored; unset or empty gives the spec default `/usr/local/share:/usr/share`.
pub fn xdg_data_dirs(xdg: Option<OsString>) -> Vec<PathBuf> {
    let listed: Vec<PathBuf> = xdg
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
        .split(':')
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .collect();
    if listed.is_empty() {
        return vec![
            PathBuf::from("/usr/local/share"),
            PathBuf::from("/usr/share"),
        ];
    }
    listed
}
/// `$XDG_RUNTIME_DIR` if it is an absolute path. The spec has no fallback for it; callers
/// that need one must create a private directory themselves.
#[cfg_attr(windows, allow(dead_code))]
pub fn xdg_runtime_dir(xdg: Option<OsString>) -> Option<PathBuf> {
    xdg.map(PathBuf::from).filter(|path| path.is_absolute())
}
#[cfg_attr(windows, allow(dead_code))]
fn xdg_config_path(xdg: Option<OsString>, home: Option<OsString>) -> io::Result<PathBuf> {
    Ok(xdg_base(xdg, home, &[".config"])?
        .join("nexpanel")
        .join("settings.json"))
}
#[cfg_attr(windows, allow(dead_code))]
fn xdg_state_log_dir(xdg: Option<OsString>, home: Option<OsString>) -> io::Result<PathBuf> {
    Ok(xdg_base(xdg, home, &[".local", "state"])?
        .join("nexpanel")
        .join("logs"))
}
/// A malformed existing file is an error, never silently replaced.
pub fn load(path: &Path) -> io::Result<Config> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(error) => return Err(error),
    };
    let config: Config = serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    config.validate()?;
    Ok(config)
}
/// Copy a damaged settings file to `settings.corrupt-<unix-ts>.json` next to it.
/// Returns `None` if there is nothing to back up.
pub fn backup_corrupt(path: &Path) -> io::Result<Option<PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let stem = path
        .file_stem()
        .map_or_else(|| "settings".into(), |s| s.to_string_lossy().into_owned());
    let mut target = path.with_file_name(format!("{stem}.corrupt-{ts}.json"));
    let mut n = 1;
    while target.exists() {
        target = path.with_file_name(format!("{stem}.corrupt-{ts}-{n}.json"));
        n += 1;
    }
    std::fs::copy(path, &target)?;
    Ok(Some(target))
}
/// Explicit save also serves as the user's deliberate reset of a damaged file.
pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    config.validate()?;
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(file.as_file_mut(), config)?;
    file.write_all(b"\n")?;
    file.as_file_mut().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_config_uses_valid_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = load(&dir.path().join("settings.json")).unwrap();
        assert!(!config.autostart);
        assert!(config.validate().is_ok());
    }
    #[test]
    fn save_replaces_previous_complete_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/settings.json");
        save(&path, &Config::default()).unwrap();
        let config = Config {
            autostart: true,
            accent: Accent::Green,
            ..Config::default()
        };
        save(&path, &config).unwrap();
        assert_eq!(load(&path).unwrap(), config);
    }
    #[test]
    fn last_tab_roundtrips_and_defaults_to_audio() {
        assert_eq!(Config::default().last_tab, 0);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let config = Config {
            last_tab: 3,
            ..Config::default()
        };
        save(&path, &config).unwrap();
        assert_eq!(load(&path).unwrap().last_tab, 3);
    }
    #[test]
    fn old_files_without_last_tab_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"autostart":true,"accent":"green"}"#).unwrap();
        let config = load(&path).unwrap();
        assert!(config.autostart);
        assert_eq!(config.last_tab, 0);
    }
    #[test]
    fn invalid_last_tab_falls_back_to_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for raw in ["5", "255", "300", "-1", "2.5", "\"x\"", "null", "[1]"] {
            std::fs::write(&path, format!(r#"{{"autostart":true,"last_tab":{raw}}}"#)).unwrap();
            let config = load(&path).unwrap();
            assert_eq!(config.last_tab, 0, "{raw}");
            assert!(config.autostart);
        }
        std::fs::write(&path, br#"{"last_tab":4}"#).unwrap();
        assert_eq!(load(&path).unwrap().last_tab, 4);
    }
    #[test]
    fn accent_indices_roundtrip_and_old_ones_are_stable() {
        for (i, a) in Accent::ALL.iter().enumerate() {
            assert_eq!(a.index(), i);
            assert_eq!(Accent::from_index(i as i32), *a);
        }
        assert_eq!(Accent::ALL[Accent::CUSTOM_INDEX], Accent::Custom);
        assert_eq!(Accent::ALL.len(), 17);
        assert_eq!(Accent::from_index(1), Accent::Purple);
        assert_eq!(Accent::from_index(3), Accent::Orange);
        assert_eq!(Accent::from_index(17), Accent::Blue);
        assert_eq!(Accent::from_index(-1), Accent::Blue);
    }
    #[test]
    fn presets_are_readable_and_distinct() {
        use crate::accent::{MIN_CONTRAST, SURFACE, contrast};
        let mut seen = Vec::new();
        for a in Accent::ALL {
            let Some(rgb) = a.rgb() else {
                assert_eq!(a, Accent::Custom);
                continue;
            };
            assert!(contrast(rgb, SURFACE) >= MIN_CONTRAST, "{a:?}");
            assert!(!seen.contains(&rgb), "{a:?}");
            seen.push(rgb);
        }
    }
    #[test]
    fn unknown_accent_falls_back_to_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"accent":"unknown","autostart":true}"#).unwrap();
        let config = load(&path).unwrap();
        assert_eq!(config.accent, Accent::Blue);
        assert!(config.autostart);
    }
    #[test]
    fn custom_accent_roundtrips_and_is_normalized() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let config = Config {
            accent: Accent::Custom,
            accent_custom: Some("#12ab34".into()),
            ..Config::default()
        };
        save(&path, &config).unwrap();
        assert_eq!(load(&path).unwrap(), config);
        std::fs::write(&path, br#"{"accent":"custom","accent_custom":"ABC"}"#).unwrap();
        assert_eq!(
            load(&path).unwrap().accent_custom.as_deref(),
            Some("#aabbcc")
        );
    }
    #[test]
    fn invalid_custom_accent_is_dropped_and_old_files_have_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for raw in ["\"nope\"", "\"#12\"", "5", "null", "[1]", "\"\""] {
            std::fs::write(&path, format!(r#"{{"accent_custom":{raw}}}"#)).unwrap();
            assert_eq!(load(&path).unwrap().accent_custom, None, "{raw}");
        }
        std::fs::write(&path, br#"{"accent":"green"}"#).unwrap();
        assert_eq!(load(&path).unwrap().accent_custom, None);
    }
    #[test]
    fn unknown_fields_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"autostart":true,"future_option":1}"#).unwrap();
        let config = load(&path).unwrap();
        assert!(config.autostart);
    }
    #[test]
    fn backup_copies_corrupt_file_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(backup_corrupt(&path).unwrap(), None);
        std::fs::write(&path, b"broken").unwrap();
        let a = backup_corrupt(&path).unwrap().unwrap();
        let b = backup_corrupt(&path).unwrap().unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read(&a).unwrap(), b"broken");
        assert!(
            a.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("settings.corrupt-")
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"broken");
    }
    #[test]
    fn corrupt_or_unknown_settings_are_preserved_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for bytes in [b"not json".as_slice(), br#"{"autostart":"yes"}"#.as_slice()] {
            std::fs::write(&path, bytes).unwrap();
            assert!(load(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }
}
#[cfg(test)]
mod search_tests {
    use super::*;
    #[test]
    fn search_options_default_for_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"autostart":true}"#).unwrap();
        let config = load(&path).unwrap();
        assert_eq!(config.search_hotkey, SearchHotkey::default());
        assert_eq!(config.search_position, SearchPosition::Center);
    }
    #[test]
    fn search_options_roundtrip_and_use_snake_case() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let config = Config {
            search_hotkey: SearchHotkey::WinAltSpace,
            search_position: SearchPosition::Top,
            ..Config::default()
        };
        save(&path, &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(r#""search_hotkey": "win_alt_space""#),
            "{text}"
        );
        assert!(text.contains(r#""search_position": "top""#), "{text}");
        assert_eq!(load(&path).unwrap(), config);
    }
    #[test]
    fn unknown_search_values_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for raw in ["\"f13\"", "3", "null", "[1]"] {
            std::fs::write(
                &path,
                format!(r#"{{"autostart":true,"search_hotkey":{raw},"search_position":{raw}}}"#),
            )
            .unwrap();
            let config = load(&path).unwrap();
            assert_eq!(config.search_hotkey, SearchHotkey::default(), "{raw}");
            assert_eq!(config.search_position, SearchPosition::Center, "{raw}");
            assert!(config.autostart);
        }
    }
    #[test]
    fn dropdown_indices_roundtrip_and_clamp() {
        for h in SearchHotkey::ALL {
            assert_eq!(SearchHotkey::from_index(h.index() as i32), h);
        }
        for p in SearchPosition::ALL {
            assert_eq!(SearchPosition::from_index(p.index() as i32), p);
        }
        assert_eq!(SearchHotkey::from_index(-1), SearchHotkey::default());
        assert_eq!(SearchHotkey::from_index(99), SearchHotkey::default());
        assert_eq!(SearchPosition::from_index(7), SearchPosition::Center);
    }
    #[test]
    fn hotkeys_are_distinct_and_labelled() {
        let labels: Vec<String> = SearchHotkey::ALL
            .iter()
            .map(|h| h.hotkey().label())
            .collect();
        let mut sorted = labels.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), SearchHotkey::ALL.len());
        let windows: Vec<String> = SearchHotkey::WINDOWS
            .iter()
            .map(|h| h.hotkey().label_with("Win"))
            .collect();
        assert_eq!(
            windows,
            ["Alt+Leertaste", "Strg+Alt+Leertaste", "Win+Alt+Leertaste"]
        );
    }
    #[test]
    fn default_hotkey_is_the_first_choice_of_the_system() {
        assert_eq!(SearchHotkey::default(), SearchHotkey::ALL[0]);
        #[cfg(windows)]
        assert_eq!(SearchHotkey::default(), SearchHotkey::AltSpace);
        #[cfg(target_os = "linux")]
        {
            // Alt+Space is the window menu of GNOME and KDE (decision 7).
            assert_eq!(SearchHotkey::default(), SearchHotkey::SuperSpace);
            assert!(!SearchHotkey::LINUX[..2].contains(&SearchHotkey::AltSpace));
            assert_eq!(SearchHotkey::LINUX.len(), SearchHotkey::ALL.len());
        }
    }
    #[test]
    fn every_choice_of_either_system_stays_readable() {
        for (raw, expected) in [
            ("alt_space", SearchHotkey::AltSpace),
            ("ctrl_alt_space", SearchHotkey::CtrlAltSpace),
            ("win_alt_space", SearchHotkey::WinAltSpace),
        ] {
            let config: Config =
                serde_json::from_str(&format!(r#"{{"search_hotkey":"{raw}"}}"#)).unwrap();
            assert_eq!(config.search_hotkey, expected, "{raw}");
        }
        // Linux-only choices: kept where they exist, the default where they do not.
        for (raw, expected) in [
            ("super_space", SearchHotkey::SuperSpace),
            ("ctrl_space", SearchHotkey::CtrlSpace),
        ] {
            let config: Config =
                serde_json::from_str(&format!(r#"{{"search_hotkey":"{raw}"}}"#)).unwrap();
            let wanted = if SearchHotkey::ALL.contains(&expected) {
                expected
            } else {
                SearchHotkey::default()
            };
            assert_eq!(config.search_hotkey, wanted, "{raw}");
        }
    }
    #[test]
    fn linux_hotkeys_use_super_and_ctrl_with_space() {
        let super_space = SearchHotkey::SuperSpace.hotkey();
        assert_eq!(super_space.modifiers, Modifiers::SUPER);
        assert_eq!(super_space.key, Key::Space);
        let ctrl_space = SearchHotkey::CtrlSpace.hotkey();
        assert_eq!(ctrl_space.modifiers, Modifiers::CTRL);
        assert_eq!(ctrl_space.label(), "Strg+Leertaste");
        assert_eq!(super_space.label_with("Super"), "Super+Leertaste");
    }
}
#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn update_options_default_for_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"autostart":true,"accent":"green"}"#).unwrap();
        let config = load(&path).unwrap();
        assert!(config.auto_update_check, "automatic check defaults to on");
        assert_eq!(config.last_update_check, 0);
        assert!(config.autostart);
    }

    #[test]
    fn update_options_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let config = Config {
            auto_update_check: false,
            last_update_check: 1_800_000_123,
            ..Config::default()
        };
        save(&path, &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""auto_update_check": false"#), "{text}");
        assert!(
            text.contains(r#""last_update_check": 1800000123"#),
            "{text}"
        );
        assert_eq!(load(&path).unwrap(), config);
    }

    #[test]
    fn invalid_timestamp_falls_back_to_never() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for raw in [
            "-5",
            "1.5",
            "\"yesterday\"",
            "null",
            "[1]",
            "99999999999999999999999",
        ] {
            std::fs::write(
                &path,
                format!(r#"{{"autostart":true,"last_update_check":{raw}}}"#),
            )
            .unwrap();
            let config = load(&path).unwrap();
            assert_eq!(config.last_update_check, 0, "{raw}");
            assert!(config.autostart);
        }
    }

    fn abs(parts: &[&str]) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.extend(parts);
        path
    }

    #[test]
    fn xdg_data_home_prefers_xdg_data_home_or_local_share() {
        let (data, home) = (abs(&["data"]), abs(&["home"]));
        assert_eq!(
            xdg_data_home(Some(data.clone().into()), Some(home.clone().into())).unwrap(),
            data
        );
        for xdg in [None, Some(OsString::new()), Some("relative/dir".into())] {
            assert_eq!(
                xdg_data_home(xdg, Some(home.clone().into())).unwrap(),
                home.join(".local").join("share")
            );
        }
        assert!(xdg_data_home(None, None).is_err());
    }

    #[test]
    fn xdg_data_dirs_default_when_unset_empty_or_unusable() {
        let default = vec![
            PathBuf::from("/usr/local/share"),
            PathBuf::from("/usr/share"),
        ];
        for xdg in [
            None,
            Some(OsString::new()),
            Some("relative:also/relative".into()),
        ] {
            assert_eq!(xdg_data_dirs(xdg), default);
        }
    }

    #[cfg(unix)]
    #[test]
    fn xdg_data_dirs_keeps_the_absolute_entries_in_order() {
        assert_eq!(
            xdg_data_dirs(Some("/a:rel:/b/c::/d".into())),
            [
                PathBuf::from("/a"),
                PathBuf::from("/b/c"),
                PathBuf::from("/d")
            ]
        );
    }
    #[test]
    fn xdg_config_prefers_xdg_config_home() {
        let xdg = abs(&["cfg"]);
        let path = xdg_config_path(Some(xdg.clone().into()), Some(abs(&["home"]).into())).unwrap();
        assert_eq!(path, xdg.join("nexpanel").join("settings.json"));
    }

    #[test]
    fn xdg_config_falls_back_to_home_dot_config() {
        let home = abs(&["home"]);
        for xdg in [None, Some(OsString::new()), Some("relative/dir".into())] {
            let path = xdg_config_path(xdg, Some(home.clone().into())).unwrap();
            assert_eq!(
                path,
                home.join(".config").join("nexpanel").join("settings.json")
            );
        }
    }

    #[test]
    fn xdg_state_log_dir_follows_xdg_state_home_or_local_state() {
        let state = abs(&["state"]);
        let home = abs(&["home"]);
        assert_eq!(
            xdg_state_log_dir(Some(state.clone().into()), Some(home.clone().into())).unwrap(),
            state.join("nexpanel").join("logs")
        );
        assert_eq!(
            xdg_state_log_dir(Some(OsString::new()), Some(home.clone().into())).unwrap(),
            home.join(".local")
                .join("state")
                .join("nexpanel")
                .join("logs")
        );
    }

    #[test]
    fn xdg_runtime_dir_needs_an_absolute_path() {
        let dir = abs(&["run"]);
        assert_eq!(xdg_runtime_dir(Some(dir.clone().into())), Some(dir));
        for value in [None, Some(OsString::new()), Some("relative/run".into())] {
            assert_eq!(xdg_runtime_dir(value), None);
        }
    }

    #[test]
    fn xdg_without_usable_base_is_not_found() {
        for home in [None, Some(OsString::new()), Some("relative".into())] {
            let error = xdg_config_path(None, home.clone()).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::NotFound);
            assert!(xdg_state_log_dir(None, home).is_err());
        }
    }
}

#[cfg(test)]
mod switch_tests {
    use super::*;
    fn load_raw(raw: &str) -> Config {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, raw).unwrap();
        load(&path).unwrap()
    }
    #[test]
    fn search_enabled_defaults_to_true_for_default_and_old_files() {
        assert!(Config::default().search_enabled);
        assert!(load_raw(r#"{"autostart":true}"#).search_enabled);
    }
    #[test]
    fn search_enabled_roundtrips_and_keeps_hotkey_and_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let config = Config {
            search_enabled: false,
            search_hotkey: SearchHotkey::WinAltSpace,
            search_position: SearchPosition::Top,
            ..Config::default()
        };
        save(&path, &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""search_enabled": false"#), "{text}");
        assert_eq!(load(&path).unwrap(), config);
    }
    #[test]
    fn invalid_search_enabled_becomes_true_and_other_values_survive() {
        for raw in [
            "\"false\"",
            "0",
            "1",
            "null",
            "[false]",
            "{}",
            "\"x\"",
            "2.5",
        ] {
            let c = load_raw(&format!(
                r#"{{"autostart":true,"accent":"green","search_enabled":{raw}}}"#
            ));
            assert!(c.search_enabled, "{raw}");
            assert!(c.autostart && c.accent == Accent::Green, "{raw}");
        }
        assert!(!load_raw(r#"{"search_enabled":false}"#).search_enabled);
        assert!(load_raw(r#"{"search_enabled":true}"#).search_enabled);
    }
}
