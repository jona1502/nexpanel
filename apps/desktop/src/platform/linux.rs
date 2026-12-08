//! Linux backend of the platform layer: XDG autostart and the single-instance guard. Window
//! placement, tray notifications and the like are still no-ops here until their phases land.
pub use super::linux_instance::Instance;
use super::{Autostart, Notifier, desktop_tools, process_wait, xdg_autostart};
use std::{io, path::PathBuf};

pub fn hide_from_alt_tab(_: &slint::Window) {}
pub fn position(_: &slint::Window) {}
/// Timer alarm sound through the desktop's sound theme (`canberra-gtk-play`, `paplay`,
/// `pw-play`); not waiting for it, terminal bell if no player exists.
pub fn alarm() {
    desktop_tools::play_alarm();
}
/// Dialog (`zenity`, `kdialog`, else a notification) when settings could not be saved at exit;
/// always on stderr too.
pub fn report_shutdown_error(error: &str) {
    desktop_tools::show_error("NexPanel – Einstellungen nicht gespeichert", error);
}
/// Same for a failed start.
pub fn report_startup_error(error: &str) {
    desktop_tools::show_error("NexPanel – Start fehlgeschlagen", error);
}

/// `$XDG_CONFIG_HOME/autostart/nexpanel.desktop` (fallback `~/.config`). Only resolves the
/// path; nothing is read or written here.
fn autostart_path() -> io::Result<PathBuf> {
    let config_home = crate::config::xdg_config_home(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )?;
    Ok(xdg_autostart::entry_path(&config_home))
}
/// The running executable as UTF-8; the `.desktop` file cannot carry anything else.
fn current_exe() -> io::Result<String> {
    std::env::current_exe()?
        .into_os_string()
        .into_string()
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Pfad der Anwendung ist kein gültiges UTF-8",
            )
        })
}

/// Autostart through a `.desktop` file in `$XDG_CONFIG_HOME/autostart`. Written only on an
/// explicit `write`/`restore`, never at startup.
pub struct SystemAutostart;
impl Autostart for SystemAutostart {
    /// Raw content of the file, `None` if there was none.
    type Saved = Option<String>;
    fn read() -> io::Result<bool> {
        xdg_autostart::read_at(&autostart_path()?, &current_exe()?)
    }
    fn write(enabled: bool) -> io::Result<()> {
        xdg_autostart::write_at(&autostart_path()?, &current_exe()?, enabled)
    }
    fn saved() -> io::Result<Self::Saved> {
        xdg_autostart::saved_at(&autostart_path()?)
    }
    fn restore(saved: Self::Saved) -> io::Result<()> {
        xdg_autostart::restore_at(&autostart_path()?, saved)
    }
}

/// No notification backend yet.
pub struct SystemNotifier;
impl Notifier for SystemNotifier {
    fn notify(_: &str, _: &str) -> bool {
        false
    }
}

/// Blocks until process `pid` has exited, at most `timeout`. Returns `true` when it is gone
/// (also when it never existed) and `false` on timeout. Polls, because a process that is not
/// our child cannot be waited for (`pidfd_open` would need a newer kernel than the baseline).
pub fn wait_for_process_exit(pid: u32, timeout: std::time::Duration) -> bool {
    // pid 0 and negative values would address a whole process group in `kill`.
    let Some(pid) = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 0) else {
        return true;
    };
    process_wait::wait_until_gone(
        timeout,
        process_wait::POLL,
        || process_alive(pid),
        std::thread::sleep,
    )
}

/// Signal 0 only checks that the process exists (and that we may signal it: `EPERM` also means
/// it exists). A zombie still answers, so its `/proc` state decides.
fn process_alive(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 sends nothing; `pid` is positive.
    let exists = unsafe { libc::kill(pid, 0) } == 0
        || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH);
    exists
        && std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| process_wait::stat_state(&stat))
            .is_none_or(|state| !process_wait::is_gone_state(state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::{Command, Stdio},
        time::Duration,
    };

    #[test]
    fn waits_for_a_running_process_and_returns_once_it_has_exited() {
        let mut child = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .spawn()
            .expect("sleep is part of coreutils");
        let pid = child.id();
        assert!(
            !wait_for_process_exit(pid, Duration::from_millis(150)),
            "a running process times out"
        );
        child.kill().unwrap();
        // Killed but not yet collected: a zombie counts as gone.
        assert!(wait_for_process_exit(pid, Duration::from_secs(5)));
        child.wait().unwrap();
        assert!(wait_for_process_exit(pid, Duration::from_secs(5)));
    }

    #[test]
    fn invalid_pids_never_block() {
        assert!(wait_for_process_exit(0, Duration::from_secs(5)));
        assert!(wait_for_process_exit(u32::MAX, Duration::from_secs(5)));
    }
}
