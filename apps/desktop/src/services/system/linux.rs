//! Linux backend of the system service: CPU from `/proc/stat`, RAM from `/proc/meminfo`.
//! There is no GPU source yet, so the snapshot carries none and the UI shows "nicht verfügbar".
use super::{CpuTimes, SystemSnapshot, build_snapshot, cpu_percent, procfs};

fn cpu_times() -> Option<CpuTimes> {
    procfs::parse_cpu_times(&std::fs::read_to_string("/proc/stat").ok()?)
}
fn memory() -> Option<(u64, u64)> {
    procfs::parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[derive(Default)]
pub struct Sampler {
    cpu: Option<CpuTimes>,
    warned: bool,
}
impl super::Sampler for Sampler {
    fn start(&mut self) {
        self.cpu = cpu_times();
    }
    fn sample(&mut self) -> SystemSnapshot {
        let now = cpu_times();
        let cpu = match (self.cpu, now) {
            (Some(prev), Some(now)) => cpu_percent(prev, now),
            _ => 0.0,
        };
        self.cpu = now;
        let memory = memory();
        if (now.is_none() || memory.is_none()) && !self.warned {
            self.warned = true;
            log::warn!("/proc/stat oder /proc/meminfo nicht lesbar");
        }
        let (total, available) = memory.unwrap_or((0, 0));
        build_snapshot(cpu, total, available, None)
    }
    fn stop(&mut self) {
        self.cpu = None;
    }
}
