//! Hands a verified installer to Inno Setup.
//!
//! The setup is written into a new folder in the user's temp directory and started silently;
//! then NexPanel exits. With [`UPDATE_PARAM`] the setup waits until the app has released its
//! single-instance mutex, replaces the files and starts NexPanel again in the tray
//! (`scripts/installer.iss`). NexPanel itself never writes into its install directory.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Prefix of the folders below the temp directory that hold a downloaded setup.
pub const STAGE_PREFIX: &str = "nexpanel-update-";
/// Tells the setup that the updater started it: wait for the app to exit, start it afterwards.
pub const UPDATE_PARAM: &str = "/NEXPANELUPDATE";
/// Inno Setup log next to the setup, for diagnosing a failed silent update.
pub const LOG_FILE: &str = "setup.log";
/// Logs of earlier updates are removed after this time; the setups themselves right away.
pub const KEEP_LOGS: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Command line for a silent update, each entry one argument, passed verbatim: no wizard, no
/// message boxes (their default answers apply), no reboot, no startup prompt. Inno Setup
/// expects a quoted value as `/LOG="path"`; paths cannot contain `"` on Windows.
pub fn arguments(log: &Path) -> Vec<String> {
    vec![
        "/VERYSILENT".into(),
        "/SUPPRESSMSGBOXES".into(),
        "/NORESTART".into(),
        "/SP-".into(),
        UPDATE_PARAM.into(),
        format!("/LOG=\"{}\"", log.display()),
    ]
}

/// A setup written to disk, ready to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub dir: PathBuf,
    pub exe: PathBuf,
    pub log: PathBuf,
}

fn plain_exe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.to_ascii_lowercase().ends_with(".exe")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
}

/// Writes `data` as `name` into a new, uniquely named folder below `temp_root`. The file is
/// created fresh (never an existing one) and closed before it is started.
pub fn stage(temp_root: &Path, name: &str, data: &[u8]) -> io::Result<Staged> {
    if !plain_exe_name(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unerwarteter Dateiname für das Setup: {name}"),
        ));
    }
    let dir = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .tempdir_in(temp_root)?
        .keep();
    let exe = dir.join(name);
    let written = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&exe)?;
        file.write_all(data)?;
        file.sync_all()
    })();
    if let Err(e) = written {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(Staged {
        log: dir.join(LOG_FILE),
        exe,
        dir,
    })
}

/// Starts the staged setup and returns without waiting for it.
pub fn launch(staged: &Staged) -> io::Result<()> {
    let mut command = std::process::Command::new(&staged.exe);
    command.current_dir(&staged.dir);
    for argument in arguments(&staged.log) {
        // Verbatim: the standard quoting would turn `/LOG="a b"` into `"/LOG=\"a b\""`.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::raw_arg(&mut command, argument);
        #[cfg(not(windows))]
        command.arg(argument);
    }
    command.spawn().map(|_| ())
}

/// Removes what earlier updates left in `temp_root`: every setup at once, a folder with its
/// log once the log is older than [`KEEP_LOGS`]. Only folders named [`STAGE_PREFIX`]`*`,
/// never links. Files still in use (a setup that is still running) stay for the next start.
/// Returns how many files and folders were removed.
pub fn cleanup(temp_root: &Path, now: SystemTime) -> usize {
    let Ok(entries) = fs::read_dir(temp_root) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let is_stage = entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGE_PREFIX)
            && entry
                .file_type()
                .is_ok_and(|t| t.is_dir() && !t.is_symlink());
        if !is_stage {
            continue;
        }
        let dir = entry.path();
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            let is_exe = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
            if is_exe
                && file.file_type().is_ok_and(|t| t.is_file())
                && fs::remove_file(&path).is_ok()
            {
                removed += 1;
            }
        }
        let log_expired = fs::metadata(dir.join(LOG_FILE))
            .and_then(|m| m.modified())
            .map_or(true, |modified| {
                now.duration_since(modified).unwrap_or_default() >= KEEP_LOGS
            });
        if log_expired && fs::remove_dir_all(&dir).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "nexpanel-0.3.0-windows-x64-setup.exe";

    #[test]
    fn silent_update_arguments() {
        let args = arguments(Path::new(r"C:\Users\Jo Doe\AppData\Local\Temp\x\setup.log"));
        assert_eq!(
            args,
            [
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/SP-",
                "/NEXPANELUPDATE",
                r#"/LOG="C:\Users\Jo Doe\AppData\Local\Temp\x\setup.log""#,
            ]
        );
    }

    #[test]
    fn update_param_matches_installer_script() {
        let script = include_str!("../../../../scripts/installer.iss");
        assert!(script.contains(&format!("UpdateParam = '{UPDATE_PARAM}';")));
    }

    #[test]
    fn stages_setup_in_a_fresh_folder() {
        let root = tempfile::tempdir().unwrap();
        let a = stage(root.path(), NAME, b"MZ setup").unwrap();
        let b = stage(root.path(), NAME, b"MZ other").unwrap();
        assert_ne!(a.dir, b.dir);
        for staged in [&a, &b] {
            assert_eq!(staged.dir.parent(), Some(root.path()));
            let folder = staged.dir.file_name().unwrap().to_string_lossy();
            assert!(folder.starts_with(STAGE_PREFIX), "{folder}");
            assert_eq!(staged.exe, staged.dir.join(NAME));
            assert_eq!(staged.log, staged.dir.join(LOG_FILE));
        }
        assert_eq!(fs::read(&a.exe).unwrap(), b"MZ setup");
        assert_eq!(fs::read(&b.exe).unwrap(), b"MZ other");
    }

    #[test]
    fn refuses_names_that_are_not_a_plain_exe() {
        let root = tempfile::tempdir().unwrap();
        for name in [
            "",
            r"..\evil.exe",
            "a/b.exe",
            "setup.bat",
            "c:setup.exe",
            "setup.exe:ads",
        ] {
            assert!(stage(root.path(), name, b"MZ").is_err(), "{name:?}");
        }
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    fn staging_into_a_missing_folder_fails() {
        let root = tempfile::tempdir().unwrap();
        assert!(stage(&root.path().join("missing"), NAME, b"MZ").is_err());
    }

    #[test]
    fn cleanup_removes_setups_and_old_logs_only() {
        let root = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        // Fresh log: the setup goes, folder and log stay.
        let recent = stage(root.path(), NAME, b"MZ").unwrap();
        fs::write(&recent.log, "log").unwrap();
        // Old log: everything goes.
        let old = stage(root.path(), NAME, b"MZ").unwrap();
        fs::write(&old.log, "log").unwrap();
        fs::File::options()
            .write(true)
            .open(&old.log)
            .unwrap()
            .set_modified(now - KEEP_LOGS - Duration::from_secs(60))
            .unwrap();
        // No log (setup never ran): everything goes.
        let unused = stage(root.path(), NAME, b"MZ").unwrap();
        // Not ours.
        let foreign = root.path().join("other-update-x");
        fs::create_dir(&foreign).unwrap();
        fs::write(foreign.join("setup.exe"), "x").unwrap();
        fs::write(root.path().join("nexpanel-update-file.exe"), "x").unwrap();

        assert_eq!(cleanup(root.path(), now), 3 + 2);
        assert!(!recent.exe.exists() && recent.log.exists());
        assert!(!old.dir.exists());
        assert!(!unused.dir.exists());
        assert!(foreign.join("setup.exe").exists());
        assert!(root.path().join("nexpanel-update-file.exe").exists());
        // Nothing left to do.
        assert_eq!(cleanup(root.path(), now), 0);
        assert_eq!(cleanup(&root.path().join("missing"), now), 0);
    }
}
