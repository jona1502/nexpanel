//! Windows backend of the display service (dxva2/WMI).
use super::*;
use serde::{Deserialize, Serialize};
use windows::Win32::{
    Devices::Display::*,
    Foundation::{GetLastError, HANDLE, LPARAM, RECT},
    Graphics::Gdi::*,
};
use windows::core::BOOL;
use wmi::WMIConnection;
fn wide(v: &[u16]) -> String {
    String::from_utf16_lossy(&v[..v.iter().position(|c| *c == 0).unwrap_or(v.len())])
}
struct Physical(HANDLE);
impl Drop for Physical {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyPhysicalMonitor(self.0);
        }
    }
}
enum Control {
    Ddc {
        handle: Physical,
        min: u32,
        max: u32,
        /// Only VCP 0x10 answers; the high-level brightness API is not used.
        vcp_only: bool,
    },
    Wmi {
        path: String,
        levels: Vec<u8>,
    },
}
/// Attempts per monitor; with `PROBE_PAUSE` at most ~0.3 s of waiting.
const PROBE_ATTEMPTS: u32 = 3;
const PROBE_PAUSE: Duration = Duration::from_millis(150);
fn read_high(handle: &Physical) -> Option<(u32, u32, u32)> {
    let (mut min, mut cur, mut max) = (0, 0, 0);
    // SAFETY: valid handle and out pointers.
    (unsafe { GetMonitorBrightness(handle.0, &mut min, &mut cur, &mut max) } != 0)
        .then_some((min, cur, max))
}
fn read_vcp(handle: &Physical) -> Option<(u32, u32)> {
    let (mut cur, mut max) = (0, 0);
    // SAFETY: valid handle and out pointers.
    (unsafe { GetVCPFeatureAndVCPFeatureReply(handle.0, 0x10, None, &mut cur, Some(&mut max)) }
        != 0)
        .then_some((cur, max))
}
fn probe_monitor(name: &str, handle: &Physical) -> Option<Probe> {
    // GetMonitorCapabilities is deliberately not called: it fails on monitors that do answer
    // brightness and costs 2-5 s per monitor.
    let high = read_high(handle);
    log::debug!(
        "DDC {name}: GetMonitorBrightness {high:?} err={:?}",
        unsafe { GetLastError() }
    );
    let probe = choose_probe(high, || {
        let v = read_vcp(handle);
        log::debug!("DDC {name}: VCP 0x10 {v:?} err={:?}", unsafe {
            GetLastError()
        });
        v
    });
    log::debug!("DDC {name}: Probe {probe:?}");
    probe
}
fn write_ddc(handle: &Physical, min: u32, max: u32, vcp_only: bool, value: u8) -> bool {
    let native = native_value(min, max, value);
    write_with_fallback(
        vcp_only,
        // SAFETY: valid handle.
        || unsafe { SetMonitorBrightness(handle.0, native) } != 0,
        || unsafe { SetVCPFeature(handle.0, 0x10, native) } != 0,
    )
}
struct Target {
    id: String,
    name: String,
    source: String,
    unavailable: Option<String>,
}
fn append_target(
    rows: &mut Vec<Target>,
    fallback: String,
    metadata: Result<(String, String, String), String>,
) {
    let row = match metadata {
        Ok((id, name, source)) => Target {
            id,
            name,
            source,
            unavailable: None,
        },
        Err(error) => Target {
            id: fallback,
            name: "Monitor".into(),
            source: String::new(),
            unavailable: Some(error),
        },
    };
    rows.push(row);
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Brightness {
    instance_name: String,
    current_brightness: u8,
    level: Vec<u8>,
    active: bool,
}
#[derive(Deserialize)]
#[serde(rename = "WmiMonitorBrightnessMethods", rename_all = "PascalCase")]
struct Method {
    instance_name: String,
    #[serde(rename = "__PATH")]
    path: String,
}
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Input {
    timeout: u32,
    brightness: u8,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Output {
    return_value: u32,
}
pub(super) struct Backend {
    pub snapshot: DisplaySnapshot,
    controls: BTreeMap<String, Control>,
    wmi: Option<WMIConnection>,
    topology: Vec<(String, String)>,
    last_read: Instant,
}
fn targets() -> Result<Vec<Target>, String> {
    unsafe {
        for _ in 0..3 {
            let (mut pc, mut mc) = (0, 0);
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut pc, &mut mc)
                .ok()
                .map_err(|e| e.to_string())?;
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); pc as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mc as usize];
            let r = QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut pc,
                paths.as_mut_ptr(),
                &mut mc,
                modes.as_mut_ptr(),
                None,
            );
            if r.0 == 122 {
                continue;
            }
            r.ok().map_err(|e| e.to_string())?;
            let mut result = Vec::new();
            for p in paths.into_iter().take(pc as usize) {
                let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
                t.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: std::mem::size_of_val(&t) as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                };
                let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                s.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of_val(&s) as u32,
                    adapterId: p.sourceInfo.adapterId,
                    id: p.sourceInfo.id,
                };
                let target_result = DisplayConfigGetDeviceInfo(&mut t.header);
                let source_result = DisplayConfigGetDeviceInfo(&mut s.header);
                let fallback = format!(
                    "target:{}:{}:{}",
                    p.targetInfo.adapterId.HighPart,
                    p.targetInfo.adapterId.LowPart,
                    p.targetInfo.id
                );
                let metadata = if target_result != 0 || source_result != 0 {
                    Err(format!(
                        "Monitoridentität nicht verfügbar (Ziel: {target_result}, Quelle: {source_result}); bitte aktualisieren"
                    ))
                } else {
                    let path = wide(&t.monitorDevicePath);
                    let id = if path.is_empty() {
                        fallback.clone()
                    } else {
                        identity(&path)
                    };
                    let name = wide(&t.monitorFriendlyDeviceName);
                    Ok((
                        id,
                        if name.is_empty() {
                            "Monitor".into()
                        } else {
                            name
                        },
                        wide(&s.viewGdiDeviceName),
                    ))
                };
                append_target(&mut result, fallback, metadata);
            }
            result.sort_by(|a, b| a.id.cmp(&b.id));
            return Ok(result);
        }
        Err("Monitoranordnung hat sich wiederholt geändert; bitte aktualisieren".into())
    }
}
unsafe extern "system" fn enumerate(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    unsafe {
        let list = &mut *(data.0 as *mut Vec<(String, HMONITOR)>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(h, &mut info.monitorInfo).as_bool() {
            list.push((wide(&info.szDevice), h));
        }
        BOOL(1)
    }
}
impl Backend {
    pub fn new() -> Self {
        Self {
            snapshot: DisplaySnapshot::default(),
            controls: BTreeMap::new(),
            wmi: WMIConnection::with_namespace_path(r"ROOT\WMI").ok(),
            topology: Vec::new(),
            last_read: Instant::now(),
        }
    }
    pub fn discover(&mut self) {
        let ts = match targets() {
            Ok(v) => v,
            Err(e) => {
                log::warn!("Monitor-Erkennung fehlgeschlagen: {e}");
                self.snapshot.status = e;
                return;
            }
        };
        self.controls.clear();
        self.snapshot = DisplaySnapshot::default();
        self.topology = ts
            .iter()
            .map(|t| (t.id.clone(), t.source.clone()))
            .collect();
        let mut logical = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(enumerate),
                LPARAM(&mut logical as *mut Vec<(String, HMONITOR)> as isize),
            );
        }
        for t in &ts {
            let mut row = DisplayDevice {
                id: t.id.clone(),
                name: t.name.clone(),
                brightness: None,
                status: "DDC/CI-Helligkeit nicht verfügbar".into(),
            };
            if let Some(error) = &t.unavailable {
                row.status = error.clone();
                self.snapshot.devices.push(row);
                continue;
            }
            // Clone sources have no guaranteed target-to-physical index relationship.
            if ts.iter().filter(|other| other.source == t.source).count() != 1 {
                row.status = "Duplizierte Anzeige: Hardwarezuordnung nicht eindeutig".into();
            } else if let Some((_, h)) = logical.iter().find(|(s, _)| s == &t.source) {
                unsafe {
                    let mut n = 0;
                    let count = GetNumberOfPhysicalMonitorsFromHMONITOR(*h, &mut n);
                    log::debug!(
                        "DDC {}: Quelle '{}' gefunden, physische Monitore: {n} ({count:?})",
                        t.name,
                        t.source
                    );
                    if count.is_ok() && n <= 64 && n > 0 {
                        let mut ps = vec![PHYSICAL_MONITOR::default(); n as usize];
                        if GetPhysicalMonitorsFromHMONITOR(*h, &mut ps).is_ok() {
                            let handles: Vec<Physical> = ps
                                .into_iter()
                                .map(|p| Physical(p.hPhysicalMonitor))
                                .collect();
                            if handles.len() == 1 {
                                let handle = handles.into_iter().next().unwrap();
                                let probe = retry(
                                    PROBE_ATTEMPTS,
                                    || std::thread::sleep(PROBE_PAUSE),
                                    || probe_monitor(&t.name, &handle),
                                );
                                row.status = probe_status(probe).into();
                                if let Some(p) = probe {
                                    let (min, current, max, vcp_only) = match p {
                                        Probe::High { min, current, max } => {
                                            (min, current, max, false)
                                        }
                                        Probe::Vcp { current, max } => (0, current, max, true),
                                    };
                                    row.brightness = Some(percentage(min, max, current));
                                    self.controls.insert(
                                        t.id.clone(),
                                        Control::Ddc {
                                            handle,
                                            min,
                                            max,
                                            vcp_only,
                                        },
                                    );
                                }
                            } else {
                                row.status =
                                    "Mehrere physische Monitore: Zuordnung nicht eindeutig".into();
                            }
                        }
                    }
                }
            }
            log::debug!(
                "DDC {}: Quelle '{}' in EnumDisplayMonitors: {}; Status '{}'",
                t.name,
                t.source,
                logical.iter().any(|(s, _)| s == &t.source),
                row.status
            );
            self.snapshot.devices.push(row);
        }
        if let Some(w) = &self.wmi {
            let bs = w.raw_query::<Brightness>(
                "SELECT InstanceName, CurrentBrightness, Level, Active FROM WmiMonitorBrightness",
            );
            let ms = w.raw_query::<Method>(
                "SELECT InstanceName, __PATH FROM WmiMonitorBrightnessMethods",
            );
            if let (Ok(bs), Ok(ms)) = (bs, ms) {
                for b in bs.into_iter().filter(|b| b.active) {
                    let Some(m) = ms.iter().find(|m| m.instance_name == b.instance_name) else {
                        continue;
                    };
                    let id = identity(&b.instance_name);
                    let matches: Vec<_> = self
                        .snapshot
                        .devices
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| d.id == id)
                        .map(|(i, _)| i)
                        .collect();
                    if matches.len() == 1 {
                        let row = &mut self.snapshot.devices[matches[0]];
                        if row.brightness.is_none() {
                            row.brightness = Some(b.current_brightness.min(100));
                            row.status = "Interner Bildschirm (WMI)".into();
                            self.controls.insert(
                                row.id.clone(),
                                Control::Wmi {
                                    path: m.path.clone(),
                                    levels: b.level,
                                },
                            );
                        }
                    } else if matches.is_empty() {
                        self.snapshot.devices.push(DisplayDevice {
                            id: format!("wmi:{id}"),
                            name: format!("Interner Bildschirm ({})", b.instance_name),
                            brightness: Some(b.current_brightness.min(100)),
                            status: "WMI; keine passende aktive Anzeige".into(),
                        });
                        self.controls.insert(
                            format!("wmi:{id}"),
                            Control::Wmi {
                                path: m.path.clone(),
                                levels: b.level,
                            },
                        );
                    }
                }
            }
        }
        self.last_read = Instant::now();
    }
    pub fn refresh(&mut self, force: bool, read: Read) {
        match targets() {
            Ok(ts) => {
                let key: Vec<_> = ts.into_iter().map(|t| (t.id, t.source)).collect();
                if force
                    || key != self.topology
                    || self
                        .snapshot
                        .devices
                        .iter()
                        .any(|d| d.brightness.is_none() && self.controls.contains_key(&d.id))
                {
                    self.discover();
                    return;
                }
            }
            Err(e) => {
                self.snapshot.status = e;
                return;
            }
        }
        if read == Read::Skip
            || (read == Read::IfStale && self.last_read.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        self.last_read = Instant::now();
        for row in &mut self.snapshot.devices {
            if let Some(Control::Ddc {
                handle,
                min,
                max,
                vcp_only,
            }) = self.controls.get_mut(&row.id)
            {
                let high = if *vcp_only { None } else { read_high(handle) };
                match choose_probe(high, || read_vcp(handle)) {
                    Some(Probe::High {
                        min: mn,
                        current,
                        max: mx,
                    }) => {
                        (*min, *max) = (mn, mx);
                        row.brightness = Some(percentage(mn, mx, current));
                    }
                    Some(Probe::Vcp { current, max: mx }) => {
                        (*min, *max) = (0, mx);
                        row.brightness = Some(percentage(0, mx, current));
                    }
                    None => {
                        row.brightness = None;
                        row.status =
                            "Helligkeit konnte nicht gelesen werden; bitte aktualisieren".into();
                    }
                }
            }
        }
        let records = self.wmi.as_ref().ok_or_else(|| "WMI nicht verfügbar".to_owned()).and_then(|w| w.raw_query::<Brightness>("SELECT InstanceName, CurrentBrightness, Level, Active FROM WmiMonitorBrightness").map_err(|e| e.to_string()));
        self.apply_wmi_read(records);
    }
    fn apply_wmi_read(&mut self, records: Result<Vec<Brightness>, String>) {
        // Invalidate cached WMI values before reconciling the current active provider rows.
        // Retain the control entry so the existing refresh condition schedules rediscovery.
        let reason = match &records {
            Err(error) => format!("WMI-Helligkeit konnte nicht gelesen werden: {error}"),
            Ok(_) => {
                "Interner Bildschirm nicht mehr aktiv oder verfügbar; bitte aktualisieren".into()
            }
        };
        for row in &mut self.snapshot.devices {
            if matches!(self.controls.get(&row.id), Some(Control::Wmi { .. })) {
                row.brightness = None;
                row.status = reason.clone();
            }
        }
        if let Ok(records) = records {
            for record in records.into_iter().filter(|record| record.active) {
                let id = identity(&record.instance_name);
                for row in &mut self.snapshot.devices {
                    if (row.id == id || row.id == format!("wmi:{id}"))
                        && matches!(self.controls.get(&row.id), Some(Control::Wmi { .. }))
                    {
                        row.brightness = Some(record.current_brightness.min(100));
                        row.status = "Interner Bildschirm (WMI)".into();
                    }
                }
            }
        }
    }
    pub fn write(&mut self, id: &str, value: u8) -> Result<(), String> {
        let result = match self.controls.get(id) {
            Some(Control::Ddc {
                handle,
                min,
                max,
                vcp_only,
            }) => {
                if write_ddc(handle, *min, *max, *vcp_only, value) {
                    Ok(value)
                } else {
                    Err(format!(
                        "Helligkeit konnte nicht gesetzt werden: {:?}",
                        unsafe { GetLastError() }
                    ))
                }
            }
            Some(Control::Wmi { path, levels }) => (|| {
                let v = levels
                    .iter()
                    .copied()
                    .min_by_key(|v| v.abs_diff(value))
                    .unwrap_or(value);
                let w = self.wmi.as_ref().ok_or("WMI nicht verfügbar")?;
                let out: Output = w
                    .exec_instance_method::<Method, Output>(
                        path,
                        "WmiSetBrightness",
                        Input {
                            timeout: 0,
                            brightness: v,
                        },
                    )
                    .map_err(|e| e.to_string())?;
                if out.return_value == 0 {
                    Ok(v)
                } else {
                    Err(format!(
                        "WMI-Helligkeit meldet Fehlercode {}",
                        out.return_value
                    ))
                }
            })(),
            None => Err("Monitor entfernt; zum Verbinden aktualisieren".into()),
        };
        match result {
            Ok(v) => {
                if let Some(row) = self.snapshot.devices.iter_mut().find(|r| r.id == id) {
                    row.brightness = Some(v);
                }
                Ok(())
            }
            Err(e) => {
                if let Some(row) = self.snapshot.devices.iter_mut().find(|r| r.id == id) {
                    row.status = e.clone();
                    row.brightness = None;
                }
                Err(e)
            }
        }
    }
}
#[cfg(test)]
mod regression_tests {
    use super::*;
    #[test]
    fn metadata_failure_preserves_failed_and_healthy_targets() {
        let mut rows = Vec::new();
        append_target(
            &mut rows,
            "target:1:2:1".into(),
            Ok(("healthy-a".into(), "A".into(), "source-a".into())),
        );
        append_target(&mut rows, "target:1:2:2".into(), Err("query failed".into()));
        append_target(
            &mut rows,
            "target:1:2:3".into(),
            Ok(("healthy-b".into(), "B".into(), "source-b".into())),
        );
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            vec!["healthy-a", "target:1:2:2", "healthy-b"]
        );
        assert!(rows[1].unavailable.is_some());
        assert!(rows[0].unavailable.is_none());
        assert!(rows[2].unavailable.is_none());
    }
    fn backend() -> Backend {
        Backend {
            snapshot: DisplaySnapshot {
                devices: vec![DisplayDevice {
                    id: "display\\panel\\instance".into(),
                    name: "Internal".into(),
                    brightness: Some(70),
                    status: "WMI".into(),
                }],
                status: String::new(),
            },
            controls: BTreeMap::from([(
                "display\\panel\\instance".into(),
                Control::Wmi {
                    path: "provider path".into(),
                    levels: vec![0, 50, 100],
                },
            )]),
            wmi: None,
            topology: vec![],
            last_read: Instant::now(),
        }
    }
    fn assert_unavailable(b: &Backend) {
        assert_eq!(b.snapshot.devices[0].brightness, None);
        assert!(!b.snapshot.devices[0].status.is_empty());
        assert!(
            queue(
                &mut BTreeMap::new(),
                &b.snapshot.devices,
                DisplayCommand::SetBrightness {
                    id: "display\\panel\\instance".into(),
                    value: 30
                }
            )
            .is_err()
        );
        // Existing refresh condition must schedule rediscovery for this cached control.
        assert!(
            b.snapshot
                .devices
                .iter()
                .any(|d| d.brightness.is_none() && b.controls.contains_key(&d.id))
        );
    }
    #[test]
    fn wmi_query_failure_disables_cached_control() {
        let mut b = backend();
        b.apply_wmi_read(Err("provider failed".into()));
        assert_unavailable(&b);
    }
    #[test]
    fn wmi_missing_record_disables_cached_control() {
        let mut b = backend();
        b.apply_wmi_read(Ok(vec![]));
        assert_unavailable(&b);
    }
    #[test]
    fn wmi_inactive_record_disables_cached_control() {
        let mut b = backend();
        b.apply_wmi_read(Ok(vec![Brightness {
            instance_name: "DISPLAY\\PANEL\\INSTANCE_0".into(),
            current_brightness: 90,
            level: vec![0, 50, 100],
            active: false,
        }]));
        assert_unavailable(&b);
    }
}
