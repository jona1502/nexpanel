//! Linux backend of the display service: the laptop backlight. v1 has no DDC/CI, so external
//! monitors do not appear. The panel is read from `/sys/class/backlight` and written through
//! logind (`Session.SetBrightness`, no root and no udev rule needed in a normal login session),
//! with the sysfs file as a fallback where it is writable. No backlight means an empty list and a
//! status text, never an error. Device choice and value mapping are in `backlight.rs`.
use super::{backlight, *};
use backlight::Backlight;
use std::path::Path;
use zbus::blocking::{Connection, Proxy};

const LOGIND: &str = "org.freedesktop.login1";
/// The session of the calling process; logind resolves `auto` itself.
const SESSION_PATH: &str = "/org/freedesktop/login1/session/auto";
const SESSION_INTERFACE: &str = "org.freedesktop.login1.Session";

pub struct Backend {
    pub snapshot: DisplaySnapshot,
    control: Option<Backlight>,
    /// System bus connection, opened by the first write and dropped after a failed one.
    bus: Option<Connection>,
    last_read: Instant,
}
impl Backend {
    pub fn new() -> Self {
        Self {
            snapshot: DisplaySnapshot::default(),
            control: None,
            bus: None,
            last_read: Instant::now(),
        }
    }
    pub fn discover(&mut self) {
        self.last_read = Instant::now();
        self.control = backlight::scan(Path::new(backlight::SYSFS_ROOT))
            .into_iter()
            .next();
        self.snapshot = match &self.control {
            Some(device) => {
                log::debug!(
                    "Backlight: {} ({}, max {})",
                    device.name,
                    device.kind.label(),
                    device.max
                );
                DisplaySnapshot {
                    devices: vec![row(device, device.percent().ok())],
                    status: String::new(),
                }
            }
            None => DisplaySnapshot {
                devices: Vec::new(),
                status: backlight::NO_BACKLIGHT.into(),
            },
        };
    }
    pub fn refresh(&mut self, force: bool, read: Read) {
        let failed_before = self.snapshot.devices.iter().any(|d| d.brightness.is_none());
        // Without a device the directory is cheap to look at again; a failed write also rescans.
        if force || (read != Read::Skip && (self.control.is_none() || failed_before)) {
            self.discover();
            return;
        }
        if !backlight::due_for_read(read, self.last_read.elapsed()) {
            return;
        }
        self.last_read = Instant::now();
        let Some(device) = &self.control else { return };
        match device.percent() {
            Ok(percent) => self.snapshot.devices = vec![row(device, Some(percent))],
            Err(error) => {
                log::warn!("Backlight nicht lesbar ({}): {error}", device.name);
                self.discover();
            }
        }
    }
    pub fn write(&mut self, id: &str, value: u8) -> Result<(), String> {
        let result = match self.control.clone().filter(|d| d.id() == id) {
            Some(device) => {
                let raw = backlight::raw_for_percent(device.max, value);
                backlight::write_raw(
                    || self.set_via_logind(&device.name, raw),
                    || device.write_sysfs(raw).map_err(|e| e.to_string()),
                )
                .map(|()| backlight::percent_of(device.max, raw))
            }
            None => Err("Monitor entfernt; zum Verbinden aktualisieren".into()),
        };
        let row = self.snapshot.devices.iter_mut().find(|r| r.id == id);
        match (result, row) {
            (Ok(percent), row) => {
                if let Some(row) = row {
                    row.brightness = Some(percent);
                }
                Ok(())
            }
            (Err(e), row) => {
                if let Some(row) = row {
                    row.status = e.clone();
                    row.brightness = None;
                }
                Err(e)
            }
        }
    }
    fn set_via_logind(&mut self, name: &str, raw: u32) -> Result<(), String> {
        let connection = match &self.bus {
            Some(connection) => connection.clone(),
            None => {
                let connection = Connection::system().map_err(|e| e.to_string())?;
                self.bus = Some(connection.clone());
                connection
            }
        };
        let proxy = Proxy::new(&connection, LOGIND, SESSION_PATH, SESSION_INTERFACE)
            .map_err(|e| e.to_string())?;
        let reply: zbus::Result<()> = proxy.call("SetBrightness", &("backlight", name, raw));
        reply.map_err(|e| {
            // The bus may have restarted: connect afresh on the next write.
            self.bus = None;
            e.to_string()
        })
    }
}

fn row(device: &Backlight, percent: Option<u8>) -> DisplayDevice {
    DisplayDevice {
        id: device.id(),
        name: backlight::row_name(device),
        brightness: percent,
        status: backlight::row_status(device),
    }
}
