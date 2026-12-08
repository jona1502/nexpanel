//! Win32 backend: a hidden message-only window that receives `WM_HOTKEY` on the UI thread.
use super::{Hotkey, HotkeyBackend, HotkeyError, Key, Modifiers};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
                HWND_MESSAGE, RegisterClassW, SetWindowLongPtrW, WINDOW_EX_STYLE, WINDOW_STYLE,
                WM_HOTKEY, WNDCLASSW,
            },
        },
    },
    core::{PCWSTR, w},
};

/// `MOD_*` flag values of `RegisterHotKey`.
const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_WIN: u32 = 0x0008;
/// `VK_SPACE`.
const VK_SPACE: u32 = 0x20;
/// `VK_F1`; `VK_F2` to `VK_F24` follow directly.
const VK_F1: u32 = 0x70;
/// `ERROR_HOTKEY_ALREADY_REGISTERED`: Alt+Space is also the system menu shortcut of many apps.
const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;
/// `ERROR_INVALID_PARAMETER`.
const ERROR_INVALID_PARAMETER: u32 = 87;

impl HotkeyError {
    /// Accepts a plain Win32 error code or an `HRESULT_FROM_WIN32` value (`0x8007xxxx`).
    pub fn from_code(code: u32) -> Self {
        let win32 = if code >> 16 == 0x8007 {
            code & 0xFFFF
        } else {
            code
        };
        if win32 == ERROR_HOTKEY_ALREADY_REGISTERED {
            Self::Conflict
        } else {
            Self::Other(win32)
        }
    }
}

/// `MOD_*` mask of `RegisterHotKey` for `modifiers`.
fn modifier_flags(modifiers: Modifiers) -> u32 {
    [
        (Modifiers::ALT, MOD_ALT),
        (Modifiers::CTRL, MOD_CONTROL),
        (Modifiers::SHIFT, MOD_SHIFT),
        (Modifiers::SUPER, MOD_WIN),
    ]
    .into_iter()
    .filter(|(modifier, _)| modifiers.contains(*modifier))
    .fold(0, |flags, (_, flag)| flags | flag)
}

/// Virtual-key code of `key`; `None` for keys Windows has no code for (digits and letters use
/// their ASCII value).
fn virtual_key(key: Key) -> Option<u32> {
    match key {
        Key::Space => Some(VK_SPACE),
        Key::Char(c) if c.is_ascii_digit() || c.is_ascii_uppercase() => Some(u32::from(c)),
        Key::Char(_) => None,
        Key::Function(n @ 1..=24) => Some(VK_F1 + u32::from(n) - 1),
        Key::Function(_) => None,
    }
}

const CLASS_NAME: PCWSTR = w!("NexPanelHotkeyHost");
const HOTKEY_ID: i32 = 1;

struct Shared {
    handler: Box<dyn Fn()>,
}

/// Win32 backend: a hidden message-only window that receives `WM_HOTKEY` on the UI thread.
pub struct SystemHotkey {
    hwnd: HWND,
    /// Kept alive for the window procedure (reached through `GWLP_USERDATA`).
    _shared: Box<Shared>,
    registered: bool,
}

impl SystemHotkey {
    /// Must be called on the UI thread; `handler` runs there, inside the message pump.
    pub fn new(handler: Box<dyn Fn()>) -> Result<Self, HotkeyError> {
        let hwnd = create_window().map_err(|e| HotkeyError::from_code(e.code().0 as u32))?;
        let shared = Box::new(Shared { handler });
        // SAFETY: the pointer targets the boxed `Shared`, which `Drop` detaches again
        // before the box is freed.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*shared as *const Shared as isize);
        }
        Ok(Self {
            hwnd,
            _shared: shared,
            registered: false,
        })
    }
}

impl HotkeyBackend for SystemHotkey {
    fn register(&mut self, hotkey: Hotkey) -> Result<(), HotkeyError> {
        let Some(vk) = virtual_key(hotkey.key) else {
            return Err(HotkeyError::Other(ERROR_INVALID_PARAMETER));
        };
        // SAFETY: valid window of this thread, plain values.
        let result = unsafe {
            RegisterHotKey(
                Some(self.hwnd),
                HOTKEY_ID,
                HOT_KEY_MODIFIERS(modifier_flags(hotkey.modifiers)) | MOD_NOREPEAT,
                vk,
            )
        };
        match result {
            Ok(()) => {
                self.registered = true;
                Ok(())
            }
            Err(e) => Err(HotkeyError::from_code(e.code().0 as u32)),
        }
    }

    fn unregister(&mut self) -> Result<(), HotkeyError> {
        if !self.registered {
            return Ok(());
        }
        self.registered = false;
        // SAFETY: valid window of this thread, id registered by `register`.
        unsafe { UnregisterHotKey(Some(self.hwnd), HOTKEY_ID) }
            .map_err(|e| HotkeyError::from_code(e.code().0 as u32))
    }
}

impl Drop for SystemHotkey {
    fn drop(&mut self) {
        let _ = self.unregister();
        // SAFETY: detach the window procedure from `Shared` before anything is freed, then
        // destroy the window this host created.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_HOTKEY && wparam.0 == HOTKEY_ID as usize {
        // SAFETY: the pointer is either null or the boxed `Shared` of a live `SystemHotkey`
        // (detached in `Drop` before it is freed). Everything runs on the creating thread.
        let shared = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared).as_ref() };
        if let Some(shared) = shared {
            // A panic must not unwind through the `extern "system"` window procedure.
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (shared.handler)()))
                .is_err()
            {
                log::error!("Panik im Hotkey-Handler abgefangen");
            }
        }
        return LRESULT(0);
    }
    // SAFETY: forwards the unchanged arguments of this window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_window() -> windows::core::Result<HWND> {
    // SAFETY: standard class registration and window creation; the class name and
    // procedure are 'static. Registering twice is tolerated (class already exists).
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            w!("NexPanel Hotkey"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_win32_codes_and_hresults() {
        assert_eq!(HotkeyError::from_code(1409), HotkeyError::Conflict);
        assert_eq!(HotkeyError::from_code(0x8007_0581), HotkeyError::Conflict);
        assert_eq!(HotkeyError::from_code(1400), HotkeyError::Other(1400));
        assert_eq!(
            HotkeyError::from_code(0x8007_0578),
            HotkeyError::Other(0x578)
        );
        // Non-Win32 facility: 0x0581 low bits must not be mistaken for 1409.
        assert_eq!(
            HotkeyError::from_code(0x8004_0581),
            HotkeyError::Other(0x8004_0581)
        );
    }

    #[test]
    fn maps_modifiers_to_register_hotkey_flags() {
        assert_eq!(modifier_flags(Modifiers::NONE), 0);
        assert_eq!(modifier_flags(Modifiers::ALT), 0x1);
        assert_eq!(modifier_flags(Modifiers::CTRL | Modifiers::ALT), 0x3);
        assert_eq!(modifier_flags(Modifiers::SHIFT), 0x4);
        assert_eq!(modifier_flags(Modifiers::SUPER | Modifiers::ALT), 0x9);
        assert_eq!(
            modifier_flags(Modifiers::ALT | Modifiers::CTRL | Modifiers::SHIFT | Modifiers::SUPER),
            0xF
        );
    }

    #[test]
    fn maps_keys_to_virtual_keys() {
        assert_eq!(virtual_key(Key::Space), Some(0x20));
        assert_eq!(virtual_key(Key::Char('A')), Some(0x41));
        assert_eq!(virtual_key(Key::Char('Z')), Some(0x5A));
        assert_eq!(virtual_key(Key::Char('0')), Some(0x30));
        assert_eq!(virtual_key(Key::Char('9')), Some(0x39));
        assert_eq!(virtual_key(Key::Char('a')), None, "lower case is not a key");
        assert_eq!(virtual_key(Key::Char('-')), None);
        assert_eq!(virtual_key(Key::Function(1)), Some(0x70));
        assert_eq!(virtual_key(Key::Function(24)), Some(0x87));
        assert_eq!(virtual_key(Key::Function(0)), None);
        assert_eq!(virtual_key(Key::Function(25)), None);
    }

    #[test]
    fn default_hotkeys_map_to_the_former_win32_values() {
        // Alt+Space was `MOD_ALT` / `VK_SPACE`; the settings variants add Ctrl or Win.
        let hotkey = Hotkey::ALT_SPACE;
        assert_eq!(modifier_flags(hotkey.modifiers), MOD_ALT);
        assert_eq!(virtual_key(hotkey.key), Some(VK_SPACE));
        for (choice, flags) in [
            (
                crate::config::SearchHotkey::CtrlAltSpace,
                MOD_CONTROL | MOD_ALT,
            ),
            (crate::config::SearchHotkey::WinAltSpace, MOD_WIN | MOD_ALT),
        ] {
            let hotkey = choice.hotkey();
            assert_eq!(modifier_flags(hotkey.modifiers), flags);
            assert_eq!(virtual_key(hotkey.key), Some(VK_SPACE));
        }
    }
}
