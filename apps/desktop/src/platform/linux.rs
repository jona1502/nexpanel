//! Linux backend of the platform layer: XDG autostart. Window placement, tray notifications
//! and the like are still no-ops here until their phases land.
use super::{Autostart, Notifier, SingleInstance, xdg_autostart};
use std::{io, path::PathBuf};

pub fn hide_from_alt_tab(_: &slint::Window) {}
pub fn position(_: &slint::Window) {}
pub fn alarm() {}
pub fn report_shutdown_error(error: &str) {
    eprintln!("{error}");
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

/// No single-instance guard yet: every start is the first one.
pub struct Instance;
impl SingleInstance for Instance {
    fn acquire(_: bool) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        Ok(Some(Self))
    }
    fn open_requested(&self) -> bool {
        false
    }
}

/// No notification backend yet.
pub struct SystemNotifier;
impl Notifier for SystemNotifier {
    fn notify(_: &str, _: &str) -> bool {
        false
    }
}

pub fn wait_for_process_exit(_: u32, _: std::time::Duration) -> bool {
    true
}
