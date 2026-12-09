//! Windows backend of the platform layer: Registry autostart, named-object single instance,
//! window placement via Win32, tool-window style and message boxes.
use super::{Anchor, Area, Autostart, AutostartState, Notifier, SingleInstance, popup_bounds_at};

pub fn autostart_command(path: &str) -> String {
    format!("\"{path}\" --background")
}
/// True if the stored Run value is exactly what enabling autostart would write for `exe`
/// (stale/moved path, other quoting or missing `--background` all count as not active).
pub fn autostart_matches(stored: &str, exe: &str) -> bool {
    stored.trim().eq_ignore_ascii_case(&autostart_command(exe))
}
/// Disabling removes the Run value only if it belongs to this exe. A value pointing elsewhere
/// (e.g. the installed version while a dev build runs) is left alone.
pub fn may_remove_autostart(stored: Option<&str>, exe: &str) -> bool {
    stored.is_some_and(|s| autostart_matches(s, exe))
}
/// Tool windows get no Alt-Tab entry; `WS_EX_APPWINDOW` would force one (ADR-002).
fn tool_window_style(ex_style: u32, tool: u32, app: u32) -> u32 {
    (ex_style | tool) & !app
}
/// Sets `WS_EX_TOOLWINDOW` and clears `WS_EX_APPWINDOW` on the popup's `HWND`. Cheap and
/// idempotent, so call it after every show in case winit reset the style.
/// Limitation (Review F14): Slint creates the winit window lazily and shows it right away, and
/// winit's attribute hook cannot set extended styles, so on the very first show the style is
/// applied just after it. `with_skip_taskbar(true)` (DeleteTab at creation) keeps the taskbar
/// button away; only Alt-Tab may list the window until then.
pub fn hide_from_alt_tab(window: &slint::Window) {
    use slint::winit_030::{
        WinitWindowAccessor,
        winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
    };
    window.with_winit_window(|native| {
        let Ok(handle) = native.window_handle() else {
            return;
        };
        if let RawWindowHandle::Win32(h) = handle.as_raw() {
            apply_tool_window_style(windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _));
        }
    });
}
fn apply_tool_window_style(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };
    // SAFETY: `hwnd` belongs to the live popup window of this thread; only its extended style
    // word is read and written.
    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let wanted = tool_window_style(current as u32, WS_EX_TOOLWINDOW.0, WS_EX_APPWINDOW.0);
        if wanted != current as u32 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted as isize);
        }
    }
}
pub fn position(window: &slint::Window) {
    use slint::winit_030::WinitWindowAccessor;
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        UI::WindowsAndMessaging::GetCursorPos,
    };
    unsafe {
        let anchor = match crate::tray::icon_rect() {
            Some(icon) => Anchor::Icon(icon),
            None => {
                let mut cursor = POINT::default();
                if GetCursorPos(&mut cursor).is_err() {
                    return;
                }
                Anchor::Point((cursor.x, cursor.y))
            }
        };
        let center = anchor.center();
        let point = POINT {
            x: center.0,
            y: center.1,
        };
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let Some(bounds) = window.with_winit_window(|native| {
            let scale = native
                .available_monitors()
                .find(|m| {
                    let p = m.position();
                    let s = m.size();
                    point.x >= p.x
                        && point.y >= p.y
                        && point.x < p.x + s.width as i32
                        && point.y < p.y + s.height as i32
                })
                .map_or(native.scale_factor(), |m| m.scale_factor());
            let a = info.rcWork;
            popup_bounds_at(
                Area {
                    left: a.left,
                    top: a.top,
                    right: a.right,
                    bottom: a.bottom,
                },
                anchor,
                scale,
            )
        }) else {
            return;
        };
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
}
pub fn alarm() {
    unsafe {
        let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(
            windows::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION,
        );
    }
}

/// Task Manager stores the user's choice in `StartupApproved\Run` (binary).
/// First byte even (0x02, 0x06) = enabled, odd (0x03, 0x07) = disabled by user.
/// A missing or empty value counts as enabled. NexPanel only reads this value and never
/// writes it: overriding the user's choice is the user's call in Task Manager, and writing it
/// looked like defense evasion to Microsoft Defender.
pub fn startup_approved_enabled(data: &[u8]) -> bool {
    data.first().is_none_or(|b| b % 2 == 0)
}
/// `run_value`: the `NexPanel` Run value, `approved`: its `StartupApproved\Run` data.
pub fn autostart_state(
    run_value: Option<&str>,
    exe: &str,
    approved: Option<&[u8]>,
) -> AutostartState {
    match run_value {
        Some(v) if autostart_matches(v, exe) => {
            if approved.is_none_or(startup_approved_enabled) {
                AutostartState::On
            } else {
                AutostartState::DisabledInTaskManager
            }
        }
        _ => AutostartState::Off,
    }
}
const STARTUP_APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
fn startup_approved_data() -> std::io::Result<Option<Vec<u8>>> {
    use winreg::{
        RegKey,
        enums::{HKEY_CURRENT_USER, KEY_READ},
    };
    let key = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(STARTUP_APPROVED_KEY, KEY_READ)
    {
        Ok(k) => k,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    match key.get_raw_value("NexPanel") {
        Ok(v) => Ok(Some(v.bytes.to_vec())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
/// Autostart through `HKCU\...\Run`. The Task Manager switch in `StartupApproved\Run` is only
/// read, never written (see `startup_approved_enabled`).
pub struct SystemAutostart;
impl Autostart for SystemAutostart {
    type Saved = Option<winreg::RegValue>;
    fn read() -> std::io::Result<bool> {
        Self::state().map(AutostartState::is_on)
    }
    fn state() -> std::io::Result<AutostartState> {
        use winreg::{
            RegKey,
            enums::{HKEY_CURRENT_USER, KEY_READ},
        };
        let key = match RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_READ)
        {
            Ok(k) => k,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AutostartState::Off),
            Err(e) => return Err(e),
        };
        let value = match key.get_value::<String, _>("NexPanel") {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AutostartState::Off),
            Err(e) => return Err(e),
        };
        let exe = std::env::current_exe()?;
        let exe = exe.to_string_lossy();
        if !autostart_matches(&value, &exe) {
            return Ok(AutostartState::Off);
        }
        let approved = startup_approved_data()?;
        Ok(autostart_state(Some(&value), &exe, approved.as_deref()))
    }
    fn write(enabled: bool) -> std::io::Result<()> {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
        if enabled {
            key.set_value(
                "NexPanel",
                &autostart_command(&std::env::current_exe()?.to_string_lossy()),
            )
        } else {
            // Unreadable or non-string values are not ours to delete either.
            let stored = key.get_value::<String, _>("NexPanel").ok();
            let exe = std::env::current_exe()?;
            if !may_remove_autostart(stored.as_deref(), &exe.to_string_lossy()) {
                if stored.is_some() {
                    log::info!("Autostart-Eintrag gehört zu anderer exe, bleibt erhalten");
                }
                return Ok(());
            }
            match key.delete_value("NexPanel") {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                r => r,
            }
        }
    }
    fn saved() -> std::io::Result<Self::Saved> {
        use winreg::{
            RegKey,
            enums::{HKEY_CURRENT_USER, KEY_READ},
        };
        let key = match RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Run", KEY_READ)
        {
            Ok(key) => key,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        match key.get_raw_value("NexPanel") {
            Ok(value) => Ok(Some(value)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn restore(value: Self::Saved) -> std::io::Result<()> {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
        match value {
            Some(value) => key.set_raw_value("NexPanel", &value),
            None => match key.delete_value("NexPanel") {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                result => result,
            },
        }
    }
}

pub fn report_shutdown_error(error: &str) {
    use windows::{
        Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        core::{PCWSTR, w},
    };
    let message: Vec<u16> = error.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(message.as_ptr()),
            w!("NexPanel – Einstellungen nicht gespeichert"),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Balloon through the tray icon (the shell has no other notification channel here).
pub struct SystemNotifier;
impl Notifier for SystemNotifier {
    fn notify(title: &str, text: &str) -> bool {
        crate::tray::notify(title, text)
    }
}

/// Blocks until process `pid` has exited, at most `timeout`. Returns `true` when it is gone
/// (also when it cannot be opened, i.e. no longer exists) and `false` on timeout. Used by a
/// freshly started update instance to wait for the old one to release the single-instance mutex.
pub fn wait_for_process_exit(pid: u32, timeout: std::time::Duration) -> bool {
    use windows::Win32::{
        Foundation::{CloseHandle, WAIT_TIMEOUT},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    // SAFETY: the handle is used only for the wait and closed afterwards.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return true;
        };
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        let result = WaitForSingleObject(process, millis);
        let _ = CloseHandle(process);
        result != WAIT_TIMEOUT
    }
}

/// The named objects are scoped to the current Windows logon session.
pub struct Instance {
    mutex: windows::Win32::Foundation::HANDLE,
    open: windows::Win32::Foundation::HANDLE,
}
impl SingleInstance for Instance {
    /// With `signal_open` a second instance asks the running one to open its panel;
    /// without it (autostart `--background`) it exits silently.
    fn acquire(signal_open: bool) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        use windows::{
            Win32::{
                Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
                System::Threading::{CreateEventW, CreateMutexW, SetEvent},
            },
            core::w,
        };
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\NexPanel.Panel"))?;
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let open = match CreateEventW(None, false, false, w!("Local\\NexPanel.Open")) {
                Ok(h) => h,
                Err(e) => {
                    let _ = CloseHandle(mutex);
                    return Err(e.into());
                }
            };
            if exists {
                if signal_open {
                    let _ = SetEvent(open);
                }
                let _ = CloseHandle(open);
                let _ = CloseHandle(mutex);
                return Ok(None);
            }
            Ok(Some(Self { mutex, open }))
        }
    }
    fn open_requested(&self) -> bool {
        unsafe {
            windows::Win32::System::Threading::WaitForSingleObject(self.open, 0)
                == windows::Win32::Foundation::WAIT_OBJECT_0
        }
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.open);
            let _ = windows::Win32::Foundation::CloseHandle(self.mutex);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_style_sets_toolwindow_and_clears_appwindow() {
        const TOOL: u32 = 0x80;
        const APP: u32 = 0x4_0000;
        assert_eq!(tool_window_style(APP | 0x8, TOOL, APP), TOOL | 0x8);
        assert_eq!(tool_window_style(TOOL, TOOL, APP), TOOL);
        assert_eq!(tool_window_style(0, TOOL, APP), TOOL);
    }
    #[test]
    fn startup_approved_byte_patterns() {
        assert!(startup_approved_enabled(&[]));
        assert!(startup_approved_enabled(&[0x02, 0, 0, 0]));
        assert!(startup_approved_enabled(&[0x06, 0, 0, 0]));
        assert!(!startup_approved_enabled(&[0x03, 1, 2, 3]));
        assert!(!startup_approved_enabled(&[0x07]));
    }
    #[test]
    fn autostart_value_must_match_current_exe() {
        let exe = r"C:\Program Files\NexPanel\nexpanel.exe";
        let good = autostart_command(exe);
        assert!(autostart_matches(&good, exe));
        assert!(autostart_matches(&format!(" {good} "), exe));
        assert!(!autostart_matches(
            &autostart_command(r"C:\old\nexpanel.exe"),
            exe
        ));
        assert!(!autostart_matches(&format!(r#""{exe}""#), exe));
        assert!(!autostart_matches(&format!("{exe} --background"), exe));
        assert!(!autostart_matches("", exe));
    }
    #[test]
    fn autostart_state_combines_run_value_and_task_manager() {
        use AutostartState::*;
        let exe = r"C:\Users\a\AppData\Local\NexPanel\bin\nexpanel.exe";
        let own = autostart_command(exe);
        let other = autostart_command(r"C:\old\nexpanel.exe");
        let enabled: &[u8] = &[0x02, 0, 0, 0];
        let disabled: &[u8] = &[0x03, 0, 0, 0];
        assert_eq!(autostart_state(None, exe, None), Off);
        assert_eq!(autostart_state(Some(""), exe, None), Off);
        assert_eq!(autostart_state(Some(&other), exe, Some(disabled)), Off);
        assert_eq!(autostart_state(Some(&own), exe, None), On);
        assert_eq!(autostart_state(Some(&own), exe, Some(enabled)), On);
        assert_eq!(
            autostart_state(Some(&own), exe, Some(disabled)),
            DisabledInTaskManager
        );
        assert!(On.is_on());
        assert!(!DisabledInTaskManager.is_on());
        assert!(!Off.is_on());
    }
    #[test]
    fn disabling_removes_only_own_run_value() {
        let exe = r"C:\Users\a\AppData\Local\NexPanel\bin\nexpanel.exe";
        assert!(may_remove_autostart(Some(&autostart_command(exe)), exe));
        // A dev build must not remove the installed version's autostart.
        let dev = r"D:\src\nexpanel\target\debug\nexpanel.exe";
        assert!(!may_remove_autostart(Some(&autostart_command(dev)), exe));
        assert!(!may_remove_autostart(Some("something else"), exe));
        assert!(!may_remove_autostart(None, exe));
    }
    #[test]
    fn quotes_autostart_path() {
        assert_eq!(
            autostart_command(r"C:\Program Files\NexPanel\nexpanel.exe"),
            r#""C:\Program Files\NexPanel\nexpanel.exe" --background"#
        );
    }
}

#[cfg(test)]
mod wait_tests {
    use super::wait_for_process_exit;
    use std::{
        process::{Command, Stdio},
        time::Duration,
    };

    #[test]
    fn waits_for_a_running_process_and_returns_once_it_has_exited() {
        let mut child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .expect("ping is part of Windows");
        let pid = child.id();
        assert!(
            !wait_for_process_exit(pid, Duration::from_millis(150)),
            "a running process times out"
        );
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(wait_for_process_exit(pid, Duration::from_secs(5)));
    }

    #[test]
    fn unknown_process_counts_as_gone() {
        // PID 0xFFFF_FFF0 cannot exist; OpenProcess fails and there is nothing to wait for.
        assert!(wait_for_process_exit(
            0xFFFF_FFF0,
            Duration::from_millis(50)
        ));
    }
}
