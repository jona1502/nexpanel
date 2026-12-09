//! Fallback backend of the system service for targets without a native implementation yet.
#[derive(Default)]
pub struct Sampler;
impl super::Sampler for Sampler {
    fn start(&mut self) {}
    fn sample(&mut self) -> super::SystemSnapshot {
        super::SystemSnapshot::default()
    }
    fn stop(&mut self) {}
}
