//! Pure logic of the PulseAudio backend (volume mapping, stream naming, event mapping, peak
//! hand-over, icon lookup, meter bookkeeping). No `libpulse` types: runs and is tested on every
//! system, the Linux backend (`linux.rs`) only feeds it.
use super::AudioChange;
use std::{
    path::PathBuf,
    sync::{
        Condvar, Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

/// `PA_VOLUME_NORM`: the raw volume that stands for 100 %.
pub const VOLUME_NORM: u32 = 0x1_0000;

/// Raw PulseAudio volume as whole percent (100 % = `VOLUME_NORM`). Amplified volumes (above
/// 100 %, up to 150 % in mixers) show as 100: the slider ends there like the Windows one.
pub fn raw_to_percent(raw: u32) -> u8 {
    let percent = (u64::from(raw) * 100 + u64::from(VOLUME_NORM) / 2) / u64::from(VOLUME_NORM);
    percent.min(100) as u8
}

/// Whole percent (above 100 is cut) as raw PulseAudio volume.
pub fn percent_to_raw(percent: u8) -> u32 {
    (u32::from(percent.min(100)) * VOLUME_NORM + 50) / 100
}

/// What a sink-input announces about its application (property list values, all optional).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct InputProps {
    /// `application.name` ("Firefox").
    pub app_name: Option<String>,
    /// `application.process.binary` ("firefox").
    pub binary: Option<String>,
    /// `application.process.id`.
    pub pid: Option<u32>,
    /// `application.icon_name`.
    pub icon_name: Option<String>,
    /// `media.role` ("music", "video", "event", ...).
    pub role: Option<String>,
    /// `media.name` or the stream name ("Playback", a track title, ...).
    pub media_name: Option<String>,
}

/// An [`InputProps`] translated into the fields the shared grouping works with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Described {
    /// Event sounds (notification dings, `media.role=event`) form the "Systemsounds" row.
    pub system: bool,
    pub name: String,
    /// Stable application identity (binary name); `None` when the stream does not tell it.
    pub path: Option<String>,
    /// Application name as announced, may be empty.
    pub display: String,
    /// Process id, or the stream index when the application does not tell it (keeps anonymous
    /// streams apart).
    pub pid: u32,
    /// Icon names to try, best first.
    pub icons: Vec<String>,
}

fn clean(text: &Option<String>) -> Option<&str> {
    text.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

/// Row name, grouping identity and icon names of a sink-input.
pub fn describe(props: &InputProps, index: u32) -> Described {
    let system = clean(&props.role) == Some("event");
    let binary = clean(&props.binary);
    let binary_file = binary.map(|b| b.rsplit('/').next().unwrap_or(b));
    let app = clean(&props.app_name);
    let name = app
        .or(binary_file)
        .or_else(|| clean(&props.media_name))
        .map_or_else(|| "Unbekannte Anwendung".to_owned(), str::to_owned);
    let mut icons = Vec::new();
    let mut push = |candidate: Option<String>| {
        if let Some(candidate) = candidate.filter(|c| !c.is_empty() && !icons.contains(c)) {
            icons.push(candidate);
        }
    };
    push(clean(&props.icon_name).map(str::to_owned));
    push(binary_file.map(str::to_lowercase));
    push(app.map(|a| a.to_lowercase().replace(' ', "-")));
    Described {
        system,
        name,
        path: binary.map(str::to_owned),
        display: app.unwrap_or_default().to_owned(),
        pid: props.pid.unwrap_or(index),
        icons,
    }
}

/// Server object kinds the backend subscribes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Sink,
    SinkInput,
    Server,
    Other,
}
/// What happened to the object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    New,
    Changed,
    Removed,
}

/// Coarse refresh request for a subscription event; `None` for events nobody shows.
pub fn change_for(kind: Kind, edge: Edge) -> Option<AudioChange> {
    match (kind, edge) {
        // The default sink changed (the server event carries no more detail).
        (Kind::Server, _) => Some(AudioChange::Device),
        (Kind::Sink, Edge::New | Edge::Removed) => Some(AudioChange::Device),
        (Kind::Sink, Edge::Changed) => Some(AudioChange::Endpoint),
        (Kind::SinkInput, Edge::New | Edge::Removed) => Some(AudioChange::Sessions),
        // Also covers a stream that moved onto or off the default sink.
        (Kind::SinkInput, Edge::Changed) => Some(AudioChange::SessionValues),
        (Kind::Other, _) => None,
    }
}

/// Only streams that play on the default sink are shown (like the Windows default endpoint).
pub fn on_default_sink(input_sink: u32, default_sink: u32) -> bool {
    input_sink == default_sink
}

/// Highest absolute sample of a buffer of native-endian `f32` samples. `None` when the buffer
/// holds no complete sample. NaN and infinite samples count as silence.
pub fn peak_of_bytes(bytes: &[u8]) -> Option<f32> {
    let mut peak: Option<f32> = None;
    for chunk in bytes.chunks_exact(std::mem::size_of::<f32>()) {
        let sample = f32::from_ne_bytes(chunk.try_into().expect("chunk of four bytes")).abs();
        let sample = if sample.is_finite() { sample } else { 0. };
        peak = Some(peak.map_or(sample, |p| p.max(sample)));
    }
    peak
}

/// Latest peak of one stream, written by the PulseAudio thread and taken by the worker. Keeps
/// the maximum when several samples arrive between two takes.
#[derive(Debug)]
pub struct PeakCell(AtomicU32);
/// Bit pattern of "nothing arrived since the last take" (a NaN, real peaks are finite).
const EMPTY: u32 = u32::MAX;
impl Default for PeakCell {
    fn default() -> Self {
        Self(AtomicU32::new(EMPTY))
    }
}
impl PeakCell {
    pub fn push(&self, peak: f32) {
        let peak = if peak.is_finite() { peak.max(0.) } else { 0. };
        let _ = self
            .0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |bits| {
                Some(if bits == EMPTY {
                    peak.to_bits()
                } else {
                    f32::from_bits(bits).max(peak).to_bits()
                })
            });
    }
    /// Maximum since the previous take, `None` when nothing arrived.
    pub fn take(&self) -> Option<f32> {
        match self.0.swap(EMPTY, Ordering::AcqRel) {
            EMPTY => None,
            bits => Some(f32::from_bits(bits)),
        }
    }
}

/// How long the last peak stays when the stream delivers nothing (jitter at ~25 Hz, then a
/// paused stream falls silent instead of freezing).
pub const PEAK_HOLD: Duration = Duration::from_millis(150);

/// Peak of one stream as the meter reads it every tick.
pub fn held_peak(
    fresh: Option<f32>,
    last: Option<(f32, Instant)>,
    now: Instant,
) -> Option<(f32, Instant)> {
    match fresh {
        Some(peak) => Some((peak, now)),
        None => last.filter(|&(_, at)| now.saturating_duration_since(at) < PEAK_HOLD),
    }
}

/// Reader side of a [`PeakCell`].
#[derive(Debug, Default)]
pub struct PeakReader {
    cell: std::sync::Arc<PeakCell>,
    last: std::cell::Cell<Option<(f32, Instant)>>,
}
impl PeakReader {
    pub fn new(cell: std::sync::Arc<PeakCell>) -> Self {
        Self {
            cell,
            last: Default::default(),
        }
    }
    pub fn read(&self, now: Instant) -> f32 {
        let held = held_peak(self.cell.take(), self.last.get(), now);
        self.last.set(held);
        held.map_or(0., |(peak, _)| peak)
    }
}

/// Which meters to start and which to stop so exactly `wanted` run. Both lists sorted.
pub fn reconcile(running: &[u32], wanted: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut start: Vec<u32> = wanted
        .iter()
        .copied()
        .filter(|w| !running.contains(w))
        .collect();
    let mut stop: Vec<u32> = running
        .iter()
        .copied()
        .filter(|r| !wanted.contains(r))
        .collect();
    start.sort_unstable();
    start.dedup();
    stop.sort_unstable();
    stop.dedup();
    (start, stop)
}

/// A value handed from the PulseAudio thread to the waiting worker, with a time limit.
#[derive(Debug)]
pub struct Slot<T> {
    value: Mutex<Option<T>>,
    ready: Condvar,
}
impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            value: Mutex::new(None),
            ready: Condvar::new(),
        }
    }
}
impl<T> Slot<T> {
    /// First value wins; later ones (a callback firing twice) are dropped.
    pub fn put(&self, value: T) {
        let mut guard = self.value.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.is_none() {
            *guard = Some(value);
        }
        self.ready.notify_all();
    }
    pub fn wait(&self, timeout: Duration) -> Option<T> {
        let end = Instant::now() + timeout;
        let mut guard = self.value.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(value) = guard.take() {
                return Some(value);
            }
            let left = end.checked_duration_since(Instant::now())?;
            guard = self
                .ready
                .wait_timeout(guard, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// Sizes (folder names) tried in the icon theme, best first. SVG-only icons are not read.
const ICON_SIZES: [&str; 5] = ["48x48", "64x64", "128x128", "256x256", "32x32"];

/// Candidate files of an icon name: the `hicolor` theme and `pixmaps` in every data directory.
/// Names that would leave the icon folders (`..`, separators) yield nothing; an absolute path to
/// a PNG is used as is.
pub fn icon_candidates(name: &str, data_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name.contains("..") {
        return Vec::new();
    }
    if name.starts_with('/') {
        return if name.ends_with(".png") {
            vec![PathBuf::from(name)]
        } else {
            Vec::new()
        };
    }
    if name.contains('/') || name.contains('\\') {
        return Vec::new();
    }
    let file = format!("{name}.png");
    let mut out = Vec::new();
    for dir in data_dirs {
        for size in ICON_SIZES {
            out.push(
                dir.join("icons/hicolor")
                    .join(size)
                    .join("apps")
                    .join(&file),
            );
        }
        out.push(dir.join("pixmaps").join(&file));
    }
    out
}

/// Data directories to look for icons in: `$XDG_DATA_HOME` (default `~/.local/share`), then
/// `$XDG_DATA_DIRS` (default `/usr/local/share:/usr/share`).
pub fn data_dirs(
    home: Option<&str>,
    data_home: Option<&str>,
    data_dirs: Option<&str>,
) -> Vec<PathBuf> {
    fn non_empty(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|v| !v.is_empty())
    }
    let mut dirs = Vec::new();
    match (non_empty(data_home), non_empty(home)) {
        (Some(dir), _) => dirs.push(PathBuf::from(dir)),
        (None, Some(home)) => dirs.push(PathBuf::from(home).join(".local/share")),
        (None, None) => {}
    }
    let system = non_empty(data_dirs).unwrap_or("/usr/local/share:/usr/share");
    dirs.extend(
        system
            .split(':')
            .filter(|d| d.starts_with('/'))
            .map(PathBuf::from),
    );
    dirs
}

/// Text for the status line when the server cannot be used.
pub fn unavailable(error: &str) -> String {
    let error = error.trim();
    if error.is_empty() {
        "Audio-Server (PulseAudio/PipeWire) nicht erreichbar.".into()
    } else {
        format!("Audio-Server (PulseAudio/PipeWire) nicht erreichbar: {error}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn volume_maps_both_ways_and_clamps() {
        assert_eq!(raw_to_percent(0), 0);
        assert_eq!(raw_to_percent(VOLUME_NORM), 100);
        assert_eq!(raw_to_percent(VOLUME_NORM / 2), 50);
        // Amplified streams show as full.
        assert_eq!(raw_to_percent(VOLUME_NORM * 3 / 2), 100);
        assert_eq!(raw_to_percent(u32::MAX), 100);
        assert_eq!(percent_to_raw(0), 0);
        assert_eq!(percent_to_raw(100), VOLUME_NORM);
        assert_eq!(percent_to_raw(255), VOLUME_NORM);
        for percent in 0..=100u8 {
            assert_eq!(
                raw_to_percent(percent_to_raw(percent)),
                percent,
                "{percent}"
            );
        }
    }

    #[test]
    fn describe_prefers_app_name_and_keeps_binary_as_identity() {
        let d = describe(
            &InputProps {
                app_name: Some("Firefox".into()),
                binary: Some("firefox".into()),
                pid: Some(4242),
                icon_name: Some("firefox-esr".into()),
                ..Default::default()
            },
            9,
        );
        assert_eq!(d.name, "Firefox");
        assert_eq!(d.path.as_deref(), Some("firefox"));
        assert_eq!(d.pid, 4242);
        assert!(!d.system);
        assert_eq!(d.icons, ["firefox-esr", "firefox"]);
    }

    #[test]
    fn describe_falls_back_step_by_step() {
        let binary_only = describe(
            &InputProps {
                binary: Some("/usr/bin/mpv".into()),
                ..Default::default()
            },
            3,
        );
        assert_eq!(binary_only.name, "mpv");
        assert_eq!(binary_only.icons, ["mpv"]);
        assert_eq!(binary_only.pid, 3, "stream index stands in for the pid");
        let stream_only = describe(
            &InputProps {
                media_name: Some("  Playback  ".into()),
                ..Default::default()
            },
            5,
        );
        assert_eq!(stream_only.name, "Playback");
        assert_eq!(stream_only.path, None);
        let nothing = describe(&InputProps::default(), 1);
        assert_eq!(nothing.name, "Unbekannte Anwendung");
        assert!(nothing.display.is_empty() && nothing.icons.is_empty());
    }

    #[test]
    fn event_role_is_system_sounds() {
        let d = describe(
            &InputProps {
                role: Some("event".into()),
                app_name: Some("GNOME Shell".into()),
                ..Default::default()
            },
            1,
        );
        assert!(d.system);
        assert_eq!(d.icons, ["gnome-shell"]);
    }

    /// Group rows the way the backend builds them from stream properties.
    fn rows(streams: Vec<(u32, InputProps, u8, bool)>) -> Vec<crate::services::AudioRow> {
        let members = streams
            .into_iter()
            .map(|(index, props, volume, muted)| {
                let d = describe(&props, index);
                super::super::Member {
                    instance: index.to_string(),
                    pid: d.pid,
                    system: d.system,
                    path: d.path,
                    session_id: String::new(),
                    display: d.display,
                    name: d.name,
                    volume,
                    muted,
                    icon: None,
                    control: (),
                }
            })
            .collect();
        super::super::groups("alsa_output.pci", members)
            .into_iter()
            .map(|g| g.row)
            .collect()
    }

    #[test]
    fn streams_of_one_application_form_one_row_and_events_the_system_row() {
        let firefox = |pid| InputProps {
            app_name: Some("Firefox".into()),
            binary: Some("firefox".into()),
            pid: Some(pid),
            ..Default::default()
        };
        let rows = rows(vec![
            (10, firefox(100), 30, true),
            (11, firefox(101), 80, false),
            (
                12,
                InputProps {
                    app_name: Some("GNOME Shell".into()),
                    role: Some("event".into()),
                    ..Default::default()
                },
                50,
                false,
            ),
            (
                13,
                InputProps {
                    media_name: Some("Playback".into()),
                    ..Default::default()
                },
                40,
                false,
            ),
        ]);
        assert_eq!(rows.len(), 3);
        let firefox = rows.iter().find(|r| r.name == "Firefox").unwrap();
        assert_eq!((firefox.volume, firefox.muted), (80, false));
        assert_eq!(firefox.id, "alsa_output.pci|app:firefox");
        assert!(rows.iter().any(|r| r.name == "Systemsounds"));
        // A stream that tells nothing keeps its own row, keyed by its stream index.
        assert!(
            rows.iter()
                .any(|r| r.name == "Playback" && r.id == "alsa_output.pci|app:pid:13")
        );
    }

    #[test]
    fn events_map_to_refresh_requests() {
        assert_eq!(
            change_for(Kind::Server, Edge::Changed),
            Some(AudioChange::Device)
        );
        assert_eq!(change_for(Kind::Sink, Edge::New), Some(AudioChange::Device));
        assert_eq!(
            change_for(Kind::Sink, Edge::Removed),
            Some(AudioChange::Device)
        );
        assert_eq!(
            change_for(Kind::Sink, Edge::Changed),
            Some(AudioChange::Endpoint)
        );
        assert_eq!(
            change_for(Kind::SinkInput, Edge::New),
            Some(AudioChange::Sessions)
        );
        assert_eq!(
            change_for(Kind::SinkInput, Edge::Removed),
            Some(AudioChange::Sessions)
        );
        assert_eq!(
            change_for(Kind::SinkInput, Edge::Changed),
            Some(AudioChange::SessionValues)
        );
        assert_eq!(change_for(Kind::Other, Edge::Changed), None);
    }

    #[test]
    fn only_default_sink_streams_are_shown() {
        assert!(on_default_sink(2, 2));
        assert!(!on_default_sink(1, 2));
    }

    #[test]
    fn peak_of_bytes_takes_the_loudest_finite_sample() {
        let bytes: Vec<u8> = [0.1f32, -0.8, 0.3]
            .iter()
            .flat_map(|s| s.to_ne_bytes())
            .collect();
        assert_eq!(peak_of_bytes(&bytes), Some(0.8));
        assert_eq!(peak_of_bytes(&[]), None);
        assert_eq!(peak_of_bytes(&[1, 2, 3]), None, "incomplete sample");
        let odd: Vec<u8> = f32::NAN
            .to_ne_bytes()
            .into_iter()
            .chain(f32::INFINITY.to_ne_bytes())
            .collect();
        assert_eq!(peak_of_bytes(&odd), Some(0.));
    }

    #[test]
    fn cell_keeps_the_maximum_until_taken() {
        let cell = PeakCell::default();
        assert_eq!(cell.take(), None);
        cell.push(0.2);
        cell.push(0.7);
        cell.push(0.4);
        assert_eq!(cell.take(), Some(0.7));
        assert_eq!(cell.take(), None);
        cell.push(0.);
        assert_eq!(cell.take(), Some(0.), "silence is still a measurement");
        cell.push(f32::NAN);
        assert_eq!(cell.take(), Some(0.));
    }

    #[test]
    fn reader_holds_a_peak_briefly_then_falls_silent() {
        let cell = Arc::new(PeakCell::default());
        let reader = PeakReader::new(cell.clone());
        let t0 = Instant::now();
        assert_eq!(reader.read(t0), 0.);
        cell.push(0.5);
        assert_eq!(reader.read(t0), 0.5);
        // Jitter: no new sample for one tick keeps the value.
        assert_eq!(reader.read(t0 + Duration::from_millis(40)), 0.5);
        // A paused stream stops delivering: silence after the hold time.
        assert_eq!(reader.read(t0 + PEAK_HOLD + Duration::from_millis(1)), 0.);
        cell.push(0.25);
        assert_eq!(reader.read(t0 + Duration::from_secs(1)), 0.25);
    }

    #[test]
    fn reconcile_starts_missing_and_stops_surplus_meters() {
        assert_eq!(reconcile(&[], &[]), (vec![], vec![]));
        assert_eq!(reconcile(&[1, 2], &[2, 3]), (vec![3], vec![1]));
        assert_eq!(reconcile(&[4], &[]), (vec![], vec![4]));
        assert_eq!(reconcile(&[1], &[3, 3, 2]), (vec![2, 3], vec![1]));
        assert_eq!(reconcile(&[5, 6], &[5, 6]), (vec![], vec![]));
    }

    #[test]
    fn slot_delivers_first_value_or_times_out() {
        let slot = Arc::new(Slot::<u8>::default());
        assert_eq!(slot.wait(Duration::from_millis(5)), None);
        slot.put(1);
        slot.put(2);
        assert_eq!(slot.wait(Duration::from_millis(5)), Some(1));
        let late = Arc::new(Slot::<u8>::default());
        let sender = late.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            sender.put(7);
        });
        assert_eq!(late.wait(Duration::from_secs(5)), Some(7));
        handle.join().unwrap();
    }

    #[test]
    fn icon_candidates_search_theme_and_pixmaps_and_reject_traversal() {
        let dirs = vec![
            PathBuf::from("/home/u/.local/share"),
            PathBuf::from("/usr/share"),
        ];
        let found = icon_candidates("firefox", &dirs);
        assert_eq!(found.len(), 2 * (ICON_SIZES.len() + 1));
        assert_eq!(
            found[0],
            PathBuf::from("/home/u/.local/share/icons/hicolor/48x48/apps/firefox.png")
        );
        assert_eq!(
            found.last().unwrap(),
            &PathBuf::from("/usr/share/pixmaps/firefox.png")
        );
        assert!(icon_candidates("../../etc/passwd", &dirs).is_empty());
        assert!(icon_candidates("a/b", &dirs).is_empty());
        assert!(icon_candidates("", &dirs).is_empty());
        assert_eq!(
            icon_candidates("/opt/app/icon.png", &dirs),
            vec![PathBuf::from("/opt/app/icon.png")]
        );
        assert!(icon_candidates("/opt/app/icon.svg", &dirs).is_empty());
    }

    #[test]
    fn data_dirs_follow_the_xdg_defaults() {
        assert_eq!(
            data_dirs(Some("/home/u"), None, None),
            [
                PathBuf::from("/home/u/.local/share"),
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share")
            ]
        );
        assert_eq!(
            data_dirs(Some("/home/u"), Some("/data"), Some("/a:rel:/b")),
            [
                PathBuf::from("/data"),
                PathBuf::from("/a"),
                PathBuf::from("/b")
            ]
        );
        assert_eq!(data_dirs(None, Some(" "), Some("")).len(), 2);
    }

    #[test]
    fn unavailable_text_names_the_cause() {
        assert!(unavailable("Connection refused").ends_with("Connection refused"));
        assert!(unavailable("  ").ends_with("nicht erreichbar."));
    }
}
