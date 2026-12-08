//! Linux backend of the platform layer: XDG autostart, the single-instance guard, the popup
//! placement and desktop notifications.
pub use super::linux_instance::Instance;
use super::{
    Anchor, Autostart, Notifier, desktop_tools, linux_notify, placement, popup_bounds_at,
    process_wait, x11, xdg_autostart,
};
use std::{cell::Cell, io, path::PathBuf, sync::Mutex, time::Instant};

pub fn hide_from_alt_tab(_: &slint::Window) {}

/// The position the last tray click reported and when it came.
static TRAY_CLICK: Mutex<Option<((i32, i32), Instant)>> = Mutex::new(None);

/// Remembers where the tray host says the user clicked (`Activate(x, y)`), for the next
/// `position`.
pub fn note_tray_click(x: i32, y: i32) {
    if let Ok(mut click) = TRAY_CLICK.lock() {
        *click = Some(((x, y), Instant::now()));
    }
}

/// The click position if it is usable (see `placement::usable_click`); used up by the call.
fn take_tray_click() -> Option<(i32, i32)> {
    let (point, at) = TRAY_CLICK.lock().ok()?.take()?;
    placement::usable_click(point, at.elapsed())
}

thread_local! {
    /// Where the popup attached while it is shown (UI thread).
    static ANCHOR: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
}

/// Places the popup panel: next to the tray click, else next to the pointer, else in the corner
/// of the primary monitor beside its panel. Like on Windows it is called before and after the
/// first show and when the scale changes; the attachment point is kept while the window is
/// visible. Needs the X11 backend (XWayland in a Wayland session, where only the first two work
/// as far as the compositor feeds them to X clients).
pub fn position(window: &slint::Window) {
    use slint::winit_030::WinitWindowAccessor;
    let visible = window.is_visible();
    let click = if visible { None } else { take_tray_click() };
    if click.is_some() {
        // The first show creates the native window only after this call: keep the click for
        // the call that follows the show.
        ANCHOR.set(click);
    }
    let Some((monitors, primary)) = x11::monitors(window) else {
        return;
    };
    let x = x11::query();
    // XWayland sees the pointer only over X11 windows; over the panel it is stale.
    let trust_pointer = std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty());
    let anchor = placement::anchor_point(visible, ANCHOR.get(), click, x.pointer, trust_pointer);
    ANCHOR.set(anchor);
    let Some(selection) = placement::select(&monitors, anchor, primary, x.workarea) else {
        return;
    };
    let point =
        anchor.unwrap_or_else(|| placement::corner_point(selection.monitor, selection.work));
    let bounds = popup_bounds_at(selection.work, Anchor::Point(point), selection.scale);
    let size = slint::PhysicalSize::new(bounds.physical_size.0, bounds.physical_size.1);
    if window.size() != size {
        window.set_size(size);
    }
    window.with_winit_window(|native| {
        let desired = slint::winit_030::winit::dpi::PhysicalPosition::new(
            bounds.position.0,
            bounds.position.1,
        );
        if native.outer_position().ok() != Some(desired) {
            native.set_outer_position(desired);
        }
    });
}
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

/// Notifications through `org.freedesktop.Notifications` (see `linux_notify`); a click on one
/// is reported as `TrayEvent::NotificationClicked`.
pub struct SystemNotifier;
impl Notifier for SystemNotifier {
    fn notify(title: &str, text: &str) -> bool {
        linux_notify::send(title, text)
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
