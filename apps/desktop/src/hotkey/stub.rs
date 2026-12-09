//! Fallback backend for targets without a native hotkey implementation yet.
use super::{Hotkey, HotkeyBackend, HotkeyError};

pub struct SystemHotkey;
impl SystemHotkey {
    pub fn new(_: Box<dyn Fn()>) -> Result<Self, HotkeyError> {
        Ok(Self)
    }
}
impl HotkeyBackend for SystemHotkey {
    fn register(&mut self, _: Hotkey) -> Result<(), HotkeyError> {
        Err(HotkeyError::Other(0))
    }
    fn unregister(&mut self) -> Result<(), HotkeyError> {
        Ok(())
    }
}
