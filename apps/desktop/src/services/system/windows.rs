//! Windows backend of the system service (GetSystemTimes/PDH).
/// The PDH wildcard set is rebuilt every n-th sample: process engines come and go.
const REEXPAND_EVERY: u32 = 10;

use super::*;
use windows::{
    Win32::{
        Foundation::FILETIME,
        Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1},
        System::{
            Performance::*,
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
    },
    core::{PCWSTR, w},
};

fn filetime(f: FILETIME) -> u64 {
    (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
}
fn cpu_times() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = Default::default();
    // SAFETY: valid out pointers to local FILETIMEs.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    Some(CpuTimes {
        idle: filetime(idle),
        kernel: filetime(kernel),
        user: filetime(user),
    })
}
fn memory() -> Option<(u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: dwLength is set, pointer valid.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some((status.ullTotalPhys, status.ullAvailPhys))
}
/// Hardware adapters with name and dedicated VRAM; empty when DXGI fails.
fn adapters() -> Vec<GpuAdapter> {
    let mut list = Vec::new();
    // SAFETY: plain DXGI enumeration, COM objects are released on drop.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return list;
        };
        let mut index = 0;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            index += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & 2 != 0 {
                continue; // DXGI_ADAPTER_FLAG_SOFTWARE (Basic Render Driver)
            }
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            list.push(GpuAdapter {
                id: AdapterId {
                    high: desc.AdapterLuid.HighPart as u32,
                    low: desc.AdapterLuid.LowPart,
                },
                name: String::from_utf16_lossy(&desc.Description[..end]),
                vram_total_mb: u32::try_from(desc.DedicatedVideoMemory / 1_048_576)
                    .ok()
                    .filter(|&m| m > 0),
            });
        }
    }
    list
}

/// PDH query with the two wildcard GPU counters. Closed on drop.
struct PdhSet {
    query: PDH_HQUERY,
    engine: PDH_HCOUNTER,
    memory: Option<PDH_HCOUNTER>,
}
impl PdhSet {
    /// Opens the query and takes the baseline collection.
    fn open() -> Result<Self, u32> {
        let mut query = PDH_HQUERY(std::ptr::null_mut());
        // SAFETY: out pointer is valid; the handle is closed in Drop.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != 0 {
            return Err(status);
        }
        let mut set = PdhSet {
            query,
            engine: PDH_HCOUNTER(std::ptr::null_mut()),
            memory: None,
        };
        // SAFETY: valid query and static wide strings.
        let status = unsafe {
            PdhAddEnglishCounterW(
                query,
                w!("\\GPU Engine(*)\\Utilization Percentage"),
                0,
                &mut set.engine,
            )
        };
        if status != 0 {
            return Err(status); // Drop closes the query
        }
        let mut memory = PDH_HCOUNTER(std::ptr::null_mut());
        // SAFETY: as above. VRAM is optional; load works without it.
        let status = unsafe {
            PdhAddEnglishCounterW(
                query,
                w!("\\GPU Adapter Memory(*)\\Dedicated Usage"),
                0,
                &mut memory,
            )
        };
        if status == 0 {
            set.memory = Some(memory);
        }
        set.collect();
        Ok(set)
    }
    fn collect(&self) -> bool {
        // SAFETY: valid query handle.
        unsafe { PdhCollectQueryData(self.query) == 0 }
    }
    /// (instance, value) pairs; empty while no valid delta exists yet
    /// (first collection: PDH_CALC_NEGATIVE_DENOMINATOR / invalid data) or on error.
    fn read(&self, counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        let (mut size, mut count) = (0u32, 0u32);
        // SAFETY: size query with a null buffer is the documented protocol.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None)
        };
        if status != PDH_MORE_DATA {
            return Vec::new();
        }
        for _ in 0..4 {
            // u64 elements: 8-byte alignment as required by the item struct.
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // SAFETY: buffer holds at least `size` bytes; PDH writes `count` items plus
            // their name strings into it; they are read before the buffer drops.
            let status = unsafe {
                PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut count,
                    Some(items),
                )
            };
            if status == PDH_MORE_DATA {
                continue; // instance count grew between the calls
            }
            if status != 0 {
                return Vec::new();
            }
            // SAFETY: see above; `count` items were written.
            let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
            return items
                .iter()
                .filter(|i| {
                    i.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA
                        || i.FmtValue.CStatus == PDH_CSTATUS_NEW_DATA
                })
                .filter_map(|i| {
                    // SAFETY: name is a NUL-terminated string inside `buffer`; the value
                    // was requested as PDH_FMT_DOUBLE.
                    let name = unsafe { i.szName.to_string() }.ok()?;
                    Some((name, unsafe { i.FmtValue.Anonymous.doubleValue }))
                })
                .collect();
        }
        Vec::new()
    }
}
impl Drop for PdhSet {
    fn drop(&mut self) {
        // SAFETY: closes the query and its counters.
        unsafe { PdhCloseQuery(self.query) };
    }
}

#[derive(Default)]
pub struct Sampler {
    cpu: Option<CpuTimes>,
    pdh: Option<PdhSet>,
    adapters: Option<Vec<GpuAdapter>>,
    samples: u32,
    last_gpu: Option<GpuReading>,
    warned: bool,
}
impl super::Sampler for Sampler {
    fn start(&mut self) {
        self.cpu = cpu_times();
        self.samples = 0;
        self.adapters.get_or_insert_with(adapters);
        self.pdh = match PdhSet::open() {
            Ok(set) => Some(set),
            Err(status) => {
                log::warn!("GPU-Zähler nicht verfügbar (PDH 0x{status:08X})");
                None
            }
        };
    }
    fn sample(&mut self) -> SystemSnapshot {
        let cpu = match (self.cpu, cpu_times()) {
            (Some(prev), Some(now)) => {
                self.cpu = Some(now);
                cpu_percent(prev, now)
            }
            (_, now) => {
                self.cpu = now;
                0.0
            }
        };
        let (total, avail) = memory().unwrap_or((0, 0));
        if let Some(set) = &self.pdh {
            self.samples += 1;
            // Rebuild (and prime) a fresh set now, swap after reading from the old one:
            // no gap in values, new process engines get picked up.
            let fresh = self
                .samples
                .is_multiple_of(REEXPAND_EVERY)
                .then(|| PdhSet::open().ok())
                .flatten();
            if set.collect() {
                let engines = set.read(set.engine);
                let memory = set.memory.map(|m| set.read(m)).unwrap_or_default();
                let adapters = self.adapters.as_deref().unwrap_or_default();
                match aggregate_gpu(&engines, &memory, adapters) {
                    Some(reading) => self.last_gpu = Some(reading),
                    None if self.samples >= 2 && self.last_gpu.is_none() && !self.warned => {
                        self.warned = true;
                        log::warn!("GPU-Zähler liefern keine Engine-Werte");
                    }
                    None => {}
                }
            }
            if let Some(fresh) = fresh {
                self.pdh = Some(fresh);
            }
        }
        let gpu = self.pdh.as_ref().and_then(|_| self.last_gpu.clone());
        build_snapshot(cpu, total, avail, gpu)
    }
    fn stop(&mut self) {
        self.pdh = None;
        self.cpu = None;
        self.last_gpu = None;
    }
}
