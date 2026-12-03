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
};

/// Prefix of the folders below the temp directory that hold a downloaded setup.
pub const STAGE_PREFIX: &str = "nexpanel-update-";
/// Tells the setup that the updater started it: wait for the app to exit, start it afterwards.
pub const UPDATE_PARAM: &str = "/NEXPANELUPDATE";
/// Inno Setup log next to the setup, for diagnosing a failed silent update.
pub const LOG_FILE: &str = "setup.log";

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
}
