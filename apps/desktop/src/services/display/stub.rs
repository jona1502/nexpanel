//! Fallback backend of the display service for targets without a native implementation yet.
use super::*;
pub struct Backend {
    pub snapshot: DisplaySnapshot,
}
impl Backend {
    pub fn new() -> Self {
        Self {
            snapshot: DisplaySnapshot {
                devices: vec![],
                status: "Monitorsteuerung benötigt Windows oder Linux".into(),
            },
        }
    }
    pub fn discover(&mut self) {}
    pub fn refresh(&mut self, _: bool, _: Read) {}
    pub fn write(&mut self, _: &str, _: u8) -> Result<(), String> {
        Err("Windows erforderlich".into())
    }
}
