//! Hands a verified installer to Inno Setup.
//!
//! The setup is written into a new folder in the user's temp directory and started silently;
//! then NexPanel exits. With [`UPDATE_PARAM`] the setup waits until the app has released its
//! single-instance mutex, replaces the files and starts NexPanel again in the tray
//! (`scripts/installer.iss`). NexPanel itself never writes into its install directory.

use std::{io, path::Path, path::PathBuf};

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
}
