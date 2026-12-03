//! Finds out whether the running exe is an installation the updater may update.
//!
//! Layout and marker come from `scripts/installer.iss` (and `scripts/install.ps1`): the
//! install directory holds `nexpanel.exe` plus `.nexpanel-install.json`. Only a directory
//! with a matching marker counts, so a development build is never touched. The files
//! themselves are replaced by the setup (`super::setup`), never by NexPanel.

use super::{
    engine::EXE_NAME,
    machine::{ErrorKind, UpdateError},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const MARKER_FILE: &str = ".nexpanel-install.json";
/// Uninstaller that Inno Setup (`scripts/installer.iss`) puts into the install directory.
/// `install.ps1` installs have the marker but not this file.
pub const UNINSTALLER: &str = "unins000.exe";
/// Accepted for compatibility: the in-place updater of NexPanel 0.2.x starts the new version
/// with `--wait-pid <pid>` so it waits for the old process to release the single-instance
/// mutex. Current versions update through the setup and never pass it.
pub const WAIT_PID_ARG: &str = "--wait-pid";
/// Files the in-place updater of NexPanel 0.2.x replaced; it left `<name>.old`/`<name>.new`.
const LEGACY_FILES: [&str; 6] = [
    "install.ps1",
    "uninstall.ps1",
    "README.md",
    "THIRD-PARTY-NOTICES.md",
    "VERSION.txt",
    EXE_NAME,
];

/// Not an installation the updater may update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallError(pub String);

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<InstallError> for UpdateError {
    fn from(error: InstallError) -> Self {
        Self::new(ErrorKind::NotInstalled, error.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub dir: PathBuf,
}

/// Lowercase, forward slashes to backslashes, no `\\?\` prefix, no trailing separator.
fn normalized(path: &str) -> String {
    let path = path.trim().replace('/', "\\");
    let path = path.strip_prefix("\\\\?\\").unwrap_or(&path);
    path.trim_end_matches('\\').to_lowercase()
}

pub fn same_path(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && normalized(a) == normalized(b)
}

/// The directory of the running exe if it is a managed install (marker present and matching).
pub fn detect_target(current_exe: &Path) -> Result<Target, InstallError> {
    let not_managed = |why: &str| InstallError(why.to_owned());
    let dir = current_exe
        .parent()
        .ok_or_else(|| not_managed("kein Installationsordner"))?;
    let name_ok = current_exe
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(EXE_NAME));
    if !name_ok {
        return Err(not_managed("die laufende Datei heißt nicht nexpanel.exe"));
    }
    let bytes = fs::read(dir.join(MARKER_FILE)).map_err(|_| {
        not_managed("keine Installationsmarkierung (nicht per install.ps1 installiert)")
    })?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let marker: serde_json::Value =
        serde_json::from_str(text).map_err(|_| not_managed("Installationsmarkierung unlesbar"))?;
    let product_ok = marker.get("product").and_then(|v| v.as_str()) == Some("NexPanel");
    let dir_ok = marker
        .get("directory")
        .and_then(|v| v.as_str())
        .is_some_and(|d| same_path(d, &dir.to_string_lossy()));
    if !product_ok || !dir_ok {
        return Err(not_managed(
            "Installationsmarkierung passt nicht zu diesem Ordner",
        ));
    }
    Ok(Target {
        dir: dir.to_path_buf(),
    })
}

/// Like [`detect_target`], but only for installs made by the setup: only those can be
/// updated by running a newer setup over them.
pub fn detect_setup_target(current_exe: &Path) -> Result<Target, InstallError> {
    let target = detect_target(current_exe)?;
    if !target.dir.join(UNINSTALLER).is_file() {
        return Err(InstallError(
            "nicht mit dem Setup installiert (install.ps1); automatische Updates nur mit dem Setup"
                .into(),
        ));
    }
    Ok(target)
}

fn sibling(dir: &Path, name: &str, suffix: &str) -> PathBuf {
    dir.join(format!("{name}{suffix}"))
}

/// Removes `.old` and `.new` leftovers of an in-place update made by NexPanel 0.2.x. Returns how many were removed.
/// Files that are still locked are left for the next start.
pub fn cleanup_old(dir: &Path) -> usize {
    let mut removed = 0;
    for name in LEGACY_FILES {
        for suffix in [".old", ".new"] {
            let path = sibling(dir, name, suffix);
            if path.is_file() && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, data: &str) {
        fs::write(dir.join(name), data).unwrap();
    }
    fn install_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        write(p, "nexpanel.exe", "old exe");
        write(p, "VERSION.txt", "0.1.0");
        write(p, "README.md", "old readme");
        write(p, "install.ps1", "old install");
        let marker = format!(
            r#"{{"product":"NexPanel","directory":{},"version":"0.1.0"}}"#,
            serde_json::to_string(&p.to_string_lossy()).unwrap()
        );
        write(p, MARKER_FILE, &marker);
        dir
    }

    #[test]
    fn detects_managed_install_by_marker() {
        let dir = install_dir();
        let exe = dir.path().join("nexpanel.exe");
        assert_eq!(detect_target(&exe).unwrap().dir, dir.path());
        // Marker with a UTF-8 BOM (Windows PowerShell 5.1 writes one).
        let marker = fs::read(dir.path().join(MARKER_FILE)).unwrap();
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend(marker);
        fs::write(dir.path().join(MARKER_FILE), bom).unwrap();
        assert!(detect_target(&exe).is_ok());
    }

    #[test]
    fn setup_installs_are_told_apart_from_install_ps1() {
        let dir = install_dir();
        let exe = dir.path().join("nexpanel.exe");
        // install.ps1: marker only.
        assert!(matches!(detect_setup_target(&exe), Err(InstallError(_))));
        write(dir.path(), UNINSTALLER, "uninstaller");
        assert_eq!(detect_setup_target(&exe).unwrap().dir, dir.path());
        // The uninstaller alone does not make a managed install.
        fs::remove_file(dir.path().join(MARKER_FILE)).unwrap();
        assert!(detect_setup_target(&exe).is_err());
        // A directory with the uninstaller's name does not count either.
        let other = install_dir();
        fs::create_dir(other.path().join(UNINSTALLER)).unwrap();
        assert!(detect_setup_target(&other.path().join("nexpanel.exe")).is_err());
    }

    #[test]
    fn unmanaged_installs_are_refused() {
        let dir = install_dir();
        let exe = dir.path().join("nexpanel.exe");
        let other = tempfile::tempdir().unwrap();
        // No marker.
        assert!(matches!(
            detect_target(&other.path().join("nexpanel.exe")),
            Err(InstallError(_))
        ));
        // Marker of another directory (copied folder).
        fs::copy(dir.path().join(MARKER_FILE), other.path().join(MARKER_FILE)).unwrap();
        assert!(matches!(
            detect_target(&other.path().join("nexpanel.exe")),
            Err(InstallError(_))
        ));
        // Wrong product, broken JSON, wrong exe name.
        write(
            dir.path(),
            MARKER_FILE,
            r#"{"product":"Other","directory":"x"}"#,
        );
        assert!(detect_target(&exe).is_err());
        write(dir.path(), MARKER_FILE, "{ nope");
        assert!(detect_target(&exe).is_err());
        let dev = dir.path().join("something-else.exe");
        assert!(detect_target(&dev).is_err());
    }

    #[test]
    fn path_comparison_ignores_case_slashes_and_verbatim_prefix() {
        assert!(same_path(
            "C:\\Users\\A\\NexPanel\\bin",
            "c:/users/a/nexpanel/bin/"
        ));
        assert!(same_path("\\\\?\\C:\\x", "C:\\X"));
        assert!(!same_path("C:\\x", "C:\\y"));
        assert!(!same_path("", ""));
    }

    #[test]
    fn cleanup_removes_leftovers_of_in_place_updates_only() {
        let dir = install_dir();
        let p = dir.path();
        write(p, "settings.json.old", "mine");
        write(p, "README.md.new", "x");
        write(p, "nexpanel.exe.old", "x");
        assert_eq!(cleanup_old(p), 2);
        assert!(p.join("settings.json.old").exists());
        assert_eq!(cleanup_old(p), 0);
    }
}
