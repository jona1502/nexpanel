//! Fallback backend of the audio service for targets without a native implementation yet.
use super::*;
pub(super) struct Backend;
impl Backend {
    pub(super) fn new(_: Option<Sender<AudioCommand>>) -> Result<Self, String> {
        Err("Audio-Steuerung benötigt Windows.".into())
    }
    pub(super) fn mark(&mut self, _: Dirty) {}
    pub(super) fn refresh(&mut self) -> AudioSnapshot {
        diagnose()
    }
    pub(super) fn set_metering(&mut self, _: bool) {}
    pub(super) fn peaks(&self) -> Vec<(String, f32)> {
        Vec::new()
    }
    pub(super) fn write(&mut self, _: AudioCommand) -> Result<(), String> {
        Err("Audio-Steuerung benötigt Windows.".into())
    }
}
pub(super) fn diagnose() -> AudioSnapshot {
    AudioSnapshot {
        status: "Audio-Steuerung benötigt Windows.".into(),
        ..Default::default()
    }
}
