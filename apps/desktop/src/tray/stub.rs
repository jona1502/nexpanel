//! Fallback tray for targets without a native implementation yet: no icon, no events.
use super::TrayEvent;

pub struct TrayHost;
impl TrayHost {
    pub fn new(
        _: Box<dyn Fn(TrayEvent)>,
        _: Box<dyn Fn() -> bool>,
    ) -> Result<Self, std::io::Error> {
        Ok(Self)
    }
}
impl TrayHost {
    /// No tray icon exists on these systems.
    pub fn available(&self) -> bool {
        false
    }
    pub fn notify(&self, _: &str, _: &str) -> bool {
        false
    }
}
pub fn notify(_: &str, _: &str) -> bool {
    false
}
pub fn is_foreground(_: &slint::Window) -> bool {
    true
}
pub fn tray_pressed() -> bool {
    false
}
pub fn icon_rect() -> Option<crate::platform::Area> {
    None
}
