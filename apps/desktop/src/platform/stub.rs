//! Fallback backend for targets without a native implementation yet: every operation is a
//! no-op or reports that it is unsupported.
use super::{Autostart, Notifier, SingleInstance};

pub fn hide_from_alt_tab(_: &slint::Window) {}
pub fn position(_: &slint::Window) {}
pub fn alarm() {}
pub fn report_shutdown_error(error: &str) {
    eprintln!("{error}");
}
/// No autostart backend yet: nothing is ever active and enabling it fails.
pub struct SystemAutostart;
impl Autostart for SystemAutostart {
    type Saved = ();
    fn read() -> std::io::Result<bool> {
        Ok(false)
    }
    fn write(_: bool) -> std::io::Result<()> {
        Err(std::io::Error::other("Autostart benötigt Windows"))
    }
    fn saved() -> std::io::Result<Self::Saved> {
        Ok(())
    }
    fn restore(_: Self::Saved) -> std::io::Result<()> {
        Ok(())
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
