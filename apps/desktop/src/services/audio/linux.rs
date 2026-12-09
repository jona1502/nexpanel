//! Linux backend of the audio service: the PulseAudio protocol through `libpulse` (PipeWire
//! answers it through `pipewire-pulse`). Shows the default output device (master volume and
//! mute) and the streams playing on it, grouped per application, with level meters.
//!
//! Every libpulse object lives on the audio worker thread and is only touched while holding the
//! threaded mainloop lock. libpulse's own thread runs the callbacks; they only send a tiny
//! message to the worker, fill a thread-safe slot or write an atomic peak.
use super::pulse::{self, Edge, InputProps, Kind, PeakCell, PeakReader, Slot};
use super::*;
use libpulse_binding::{
    callbacks::ListResult,
    context::{
        Context, FlagSet as ContextFlags, State as ContextState,
        subscribe::{Facility, InterestMaskSet, Operation as Change},
    },
    def::BufferAttr,
    mainloop::threaded::Mainloop,
    operation::{Operation, State as OperationState},
    proplist::{Proplist, properties},
    sample::{Format, Spec},
    stream::{FlagSet as StreamFlags, PeekResult, State as StreamState, Stream},
    volume::{ChannelVolumes, Volume},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

/// Name of the "default output" for `get_sink_info_by_name`.
const DEFAULT_SINK: &str = "@DEFAULT_SINK@";
/// Longest wait for the server to accept the connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Longest wait for the answer to one request.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// Sample rate of the meter streams: one peak per tick (the meter ticks at ~25 Hz).
const METER_RATE: u32 = 25;

/// The default output device as the server reports it.
struct SinkData {
    index: u32,
    name: String,
    description: String,
    /// Name of the source that monitors this sink (meter streams record from it).
    monitor: Option<String>,
    volume: ChannelVolumes,
    muted: bool,
}
/// One playback stream as the server reports it.
struct InputData {
    index: u32,
    sink: u32,
    volume: ChannelVolumes,
    muted: bool,
    has_volume: bool,
    props: InputProps,
}

/// A sink or a sink-input, addressed by its server index.
#[derive(Clone, Copy)]
enum Target {
    Sink(u32),
    Input(u32),
}
/// One change request.
#[derive(Clone, Copy)]
enum Write {
    Volume(ChannelVolumes),
    Mute(bool),
}

/// Per-stream data of a group member (never leaves the worker thread).
pub(super) struct Input {
    index: u32,
    /// Volumes as last read: a new volume keeps the balance between the channels.
    volume: ChannelVolumes,
    peak: PeakReader,
}
impl PeakSource for Input {
    fn peak(&self) -> Option<f32> {
        Some(self.peak.read(Instant::now()))
    }
}

/// Volume of `percent` that keeps the balance of `current`.
fn scaled(current: &ChannelVolumes, percent: u8) -> ChannelVolumes {
    let raw = pulse::percent_to_raw(percent);
    let channels = if current.len() == 0 { 2 } else { current.len() };
    let mut volume = *current;
    if raw == 0 {
        volume.set(channels, Volume::MUTED);
    } else if volume.scale(Volume(raw)).is_none() {
        volume.set(channels, Volume(raw));
    }
    volume
}

/// A record stream that follows one sink-input and reports its peak.
struct Meter {
    stream: Rc<RefCell<Stream>>,
}

/// Connection to the server; closes on drop.
struct Connection {
    // Field order is drop order: the context goes before the mainloop it runs on.
    context: Rc<RefCell<Context>>,
    mainloop: Mainloop,
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.mainloop.lock();
        {
            let mut context = self.context.borrow_mut();
            context.set_state_callback(None);
            context.set_subscribe_callback(None);
            context.disconnect();
        }
        self.mainloop.unlock();
        // Joins libpulse's thread (the lock must not be held).
        self.mainloop.stop();
    }
}
impl Connection {
    /// Connects and waits until the server is ready. `events` receives the change messages
    /// (subscription); `None` = read-only (diagnostics).
    fn open(events: Option<&Sender<AudioCommand>>) -> Result<Self, String> {
        let mainloop =
            Mainloop::new().ok_or_else(|| pulse::unavailable("Hauptschleife nicht erstellt"))?;
        let mut props = Proplist::new().ok_or_else(|| pulse::unavailable("Eigenschaften"))?;
        let _ = props.set_str(properties::APPLICATION_NAME, "NexPanel");
        let _ = props.set_str(properties::APPLICATION_ICON_NAME, "audio-card");
        let context = Context::new_with_proplist(&mainloop, "NexPanel", &props)
            .ok_or_else(|| pulse::unavailable("Verbindung nicht erstellt"))?;
        let context = Rc::new(RefCell::new(context));
        if let Some(tx) = events {
            let tx = tx.clone();
            let weak = Rc::downgrade(&context);
            let mut was_ready = false;
            context
                .borrow_mut()
                .set_state_callback(Some(Box::new(move || {
                    // `connect` runs this callback itself while the context is borrowed: skip.
                    let Some(state) = weak
                        .upgrade()
                        .and_then(|c| c.try_borrow().ok().map(|c| c.get_state()))
                    else {
                        return;
                    };
                    match state {
                        ContextState::Ready => was_ready = true,
                        // The server went away: rebuild everything (once, not per failed retry).
                        ContextState::Failed | ContextState::Terminated if was_ready => {
                            was_ready = false;
                            let _ = tx.send(AudioCommand::Changed(AudioChange::Device));
                        }
                        _ => {}
                    }
                })));
        }
        // No autospawn: a missing server is reported, not started behind the user's back.
        let connected = context
            .borrow_mut()
            .connect(None, ContextFlags::NOAUTOSPAWN, None);
        // From here on `Drop` cleans up (also on every early return).
        let mut connection = Connection { context, mainloop };
        connected.map_err(|e| pulse::unavailable(&format!("{e}")))?;
        connection
            .mainloop
            .start()
            .map_err(|e| pulse::unavailable(&format!("{e}")))?;
        let started = Instant::now();
        loop {
            connection.mainloop.lock();
            let state = connection.context.borrow().get_state();
            let error = connection.context.borrow().errno();
            connection.mainloop.unlock();
            match state {
                ContextState::Ready => break,
                ContextState::Failed | ContextState::Terminated => {
                    return Err(pulse::unavailable(&format!("{error}")));
                }
                _ if started.elapsed() > CONNECT_TIMEOUT => {
                    return Err(pulse::unavailable("Zeitüberschreitung"));
                }
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        if let Some(tx) = events {
            connection.subscribe(tx.clone())?;
        }
        Ok(connection)
    }

    fn subscribe(&mut self, tx: Sender<AudioCommand>) -> Result<(), String> {
        self.mainloop.lock();
        self.context
            .borrow_mut()
            .set_subscribe_callback(Some(Box::new(move |facility, edge, _| {
                let kind = match facility {
                    Some(Facility::Sink) => Kind::Sink,
                    Some(Facility::SinkInput) => Kind::SinkInput,
                    Some(Facility::Server) => Kind::Server,
                    _ => Kind::Other,
                };
                let edge = match edge {
                    Some(Change::New) => Edge::New,
                    Some(Change::Removed) => Edge::Removed,
                    _ => Edge::Changed,
                };
                if let Some(change) = pulse::change_for(kind, edge) {
                    let _ = tx.send(AudioCommand::Changed(change));
                }
            })));
        self.mainloop.unlock();
        let mask = InterestMaskSet::SINK | InterestMaskSet::SINK_INPUT | InterestMaskSet::SERVER;
        let accepted = self.run(|context, slot| context.subscribe(mask, move |ok| slot.put(ok)))?;
        if accepted {
            Ok(())
        } else {
            Err("Audio-Ereignisse nicht verfügbar.".into())
        }
    }

    /// False once the connection is gone (server stopped).
    fn ready(&mut self) -> bool {
        self.mainloop.lock();
        let ready = self.context.borrow().get_state() == ContextState::Ready;
        self.mainloop.unlock();
        ready
    }

    /// Starts one request and waits for its answer. `start` runs under the mainloop lock; the
    /// answer arrives through the slot it is given.
    fn run<T, F: ?Sized>(
        &mut self,
        start: impl FnOnce(&mut Context, Arc<Slot<T>>) -> Operation<F>,
    ) -> Result<T, String> {
        let slot = Arc::new(Slot::default());
        self.mainloop.lock();
        if self.context.borrow().get_state() != ContextState::Ready {
            self.mainloop.unlock();
            return Err(pulse::unavailable("Verbindung getrennt"));
        }
        let mut operation = start(&mut self.context.borrow_mut(), slot.clone());
        self.mainloop.unlock();
        let answer = slot.wait(CALL_TIMEOUT);
        self.mainloop.lock();
        if answer.is_none() && operation.get_state() == OperationState::Running {
            operation.cancel();
        }
        drop(operation);
        self.mainloop.unlock();
        answer.ok_or_else(|| pulse::unavailable("Zeitüberschreitung"))
    }

    /// The default output device; `None` when the server has none.
    fn sink(&mut self) -> Result<Option<SinkData>, String> {
        self.run(|context, slot| {
            let mut found = None;
            context
                .introspect()
                .get_sink_info_by_name(DEFAULT_SINK, move |item| match item {
                    ListResult::Item(info) => {
                        found = Some(SinkData {
                            index: info.index,
                            name: info.name.as_deref().unwrap_or_default().to_owned(),
                            description: info.description.as_deref().unwrap_or_default().to_owned(),
                            monitor: info.monitor_source_name.as_deref().map(str::to_owned),
                            volume: info.volume,
                            muted: info.mute,
                        });
                    }
                    ListResult::End | ListResult::Error => slot.put(found.take()),
                })
        })
    }

    /// Every playback stream of the server.
    fn inputs(&mut self) -> Result<Vec<InputData>, String> {
        self.run(|context, slot| {
            let mut list = Vec::new();
            context
                .introspect()
                .get_sink_input_info_list(move |item| match item {
                    ListResult::Item(info) => {
                        let text = |key: &str| info.proplist.get_str(key);
                        list.push(InputData {
                            index: info.index,
                            sink: info.sink,
                            volume: info.volume,
                            muted: info.mute,
                            has_volume: info.has_volume,
                            props: InputProps {
                                app_name: text(properties::APPLICATION_NAME),
                                binary: text(properties::APPLICATION_PROCESS_BINARY),
                                pid: text(properties::APPLICATION_PROCESS_ID)
                                    .and_then(|pid| pid.trim().parse().ok()),
                                icon_name: text(properties::APPLICATION_ICON_NAME),
                                role: text(properties::MEDIA_ROLE),
                                media_name: text(properties::MEDIA_NAME)
                                    .or_else(|| info.name.as_deref().map(str::to_owned)),
                            },
                        });
                    }
                    ListResult::End | ListResult::Error => slot.put(std::mem::take(&mut list)),
                })
        })
    }

    fn write(&mut self, target: Target, write: Write) -> Result<(), String> {
        let accepted = self.run(|context, slot| {
            let mut introspect = context.introspect();
            let done = Some(Box::new(move |ok: bool| slot.put(ok)) as Box<dyn FnMut(bool)>);
            match (target, write) {
                (Target::Sink(index), Write::Volume(v)) => {
                    introspect.set_sink_volume_by_index(index, &v, done)
                }
                (Target::Sink(index), Write::Mute(m)) => {
                    introspect.set_sink_mute_by_index(index, m, done)
                }
                (Target::Input(index), Write::Volume(v)) => {
                    introspect.set_sink_input_volume(index, &v, done)
                }
                (Target::Input(index), Write::Mute(m)) => {
                    introspect.set_sink_input_mute(index, m, done)
                }
            }
        })?;
        if accepted {
            Ok(())
        } else {
            Err("Audio-Server hat die Änderung abgelehnt.".into())
        }
    }

    /// Starts a peak-detecting record stream on the monitor of the sink, bound to one
    /// sink-input. `None` when the server refuses (the row simply shows no level).
    fn open_meter(&mut self, input: u32, source: &str, cell: Arc<PeakCell>) -> Option<Meter> {
        let spec = Spec {
            format: Format::FLOAT32NE,
            rate: METER_RATE,
            channels: 1,
        };
        // One peak per period is all the meter needs; let the server pick everything else.
        let attributes = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: std::mem::size_of::<f32>() as u32,
        };
        self.mainloop.lock();
        let meter = (|| {
            let mut context = self.context.borrow_mut();
            if context.get_state() != ContextState::Ready {
                return None;
            }
            let mut stream = Stream::new(&mut context, "NexPanel-Pegel", &spec, None)?;
            stream.set_monitor_stream(input).ok()?;
            let stream = Rc::new(RefCell::new(stream));
            let weak = Rc::downgrade(&stream);
            stream
                .borrow_mut()
                .set_read_callback(Some(Box::new(move |_| {
                    let Some(stream) = weak.upgrade() else { return };
                    let Ok(mut stream) = stream.try_borrow_mut() else {
                        return;
                    };
                    loop {
                        match stream.peek() {
                            Ok(PeekResult::Data(bytes)) => {
                                if let Some(peak) = pulse::peak_of_bytes(bytes) {
                                    cell.push(peak);
                                }
                            }
                            Ok(PeekResult::Hole(_)) => {}
                            Ok(PeekResult::Empty) | Err(_) => break,
                        }
                        if stream.discard().is_err() {
                            break;
                        }
                    }
                })));
            let flags =
                StreamFlags::DONT_MOVE | StreamFlags::PEAK_DETECT | StreamFlags::ADJUST_LATENCY;
            if let Err(e) =
                stream
                    .borrow_mut()
                    .connect_record(Some(source), Some(&attributes), flags)
            {
                log::debug!("Pegel-Stream {input} nicht verbunden: {e}");
                return None;
            }
            Some(Meter { stream })
        })();
        self.mainloop.unlock();
        meter
    }

    fn meter_alive(&mut self, meter: &Meter) -> bool {
        self.mainloop.lock();
        let state = meter.stream.borrow().get_state();
        self.mainloop.unlock();
        matches!(state, StreamState::Creating | StreamState::Ready)
    }

    fn close_meter(&mut self, meter: Meter) {
        self.mainloop.lock();
        meter.stream.borrow_mut().set_read_callback(None);
        // Disconnects and releases the stream.
        drop(meter);
        self.mainloop.unlock();
    }
}

/// What the last reading of the server showed.
struct Data {
    sink: SinkData,
    master: AudioRow,
    groups: Vec<Group<Input>>,
}

thread_local! {
    /// Per icon-name list; failures are cached too so a missing icon is not searched for on
    /// every refresh.
    static ICONS: RefCell<HashMap<Vec<String>, Option<AppIcon>>> = Default::default();
}
/// Decodes a PNG into an icon; `None` for anything unreadable or oversized.
fn decode_icon(bytes: &[u8], key: u64) -> Option<AppIcon> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let image = image.to_rgba8();
    let (width, height) = image.dimensions();
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    Some(AppIcon {
        key,
        width,
        height,
        rgba: image.into_raw().into(),
    })
}
fn load_icon(names: &[String]) -> Option<AppIcon> {
    let env = |name| std::env::var(name).ok();
    let dirs = pulse::data_dirs(
        env("HOME").as_deref(),
        env("XDG_DATA_HOME").as_deref(),
        env("XDG_DATA_DIRS").as_deref(),
    );
    for name in names {
        for path in pulse::icon_candidates(name, &dirs) {
            // Icons are small; a huge file is not one.
            let Some(bytes) = std::fs::metadata(&path)
                .ok()
                .filter(|m| m.is_file() && m.len() <= 1 << 20)
                .and_then(|_| std::fs::read(&path).ok())
            else {
                continue;
            };
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            name.hash(&mut hasher);
            if let Some(icon) = decode_icon(&bytes, hasher.finish()) {
                return Some(icon);
            }
        }
    }
    None
}
fn app_icon(names: &[String]) -> Option<AppIcon> {
    if names.is_empty() {
        return None;
    }
    ICONS.with(|cache| {
        cache
            .borrow_mut()
            .entry(names.to_vec())
            .or_insert_with(|| load_icon(names))
            .clone()
    })
}

pub(super) struct Backend {
    // Field order is drop order: meters and data before the connection they belong to.
    meters: HashMap<u32, Meter>,
    data: Option<Data>,
    connection: Option<Connection>,
    failure: String,
    dirty: Dirty,
    events: Option<Sender<AudioCommand>>,
    metering: bool,
    /// Peak cell per sink-input index; survives re-enumeration so running meters stay attached.
    cells: HashMap<u32, Arc<PeakCell>>,
}
impl Drop for Backend {
    fn drop(&mut self) {
        self.close_meters();
    }
}
impl Backend {
    /// `events`: channel the subscription callbacks signal on. `None` = read-only diagnostics.
    /// Never fails: without a server the backend reports it and retries on every refresh.
    pub(super) fn new(events: Option<Sender<AudioCommand>>) -> Result<Self, String> {
        Ok(Self {
            meters: HashMap::new(),
            data: None,
            connection: None,
            failure: String::new(),
            dirty: Dirty::ALL,
            events,
            metering: false,
            cells: HashMap::new(),
        })
    }
    pub(super) fn mark(&mut self, dirty: Dirty) {
        self.dirty.insert(dirty);
    }

    fn close_meters(&mut self) {
        let meters = std::mem::take(&mut self.meters);
        if let Some(connection) = self.connection.as_mut() {
            for meter in meters.into_values() {
                connection.close_meter(meter);
            }
        }
    }
    /// Meters first: their streams must not outlive the connection.
    fn drop_connection(&mut self) {
        self.close_meters();
        self.connection = None;
    }

    /// Starts and stops meter streams so exactly the shown streams are measured (only while the
    /// UI wants levels).
    fn sync_meters(&mut self) {
        if !self.metering {
            self.close_meters();
            return;
        }
        let (Some(data), Some(connection)) = (self.data.as_ref(), self.connection.as_mut()) else {
            return;
        };
        let Some(source) = data.sink.monitor.clone() else {
            return;
        };
        // A stream the server ended is dropped here and tried again below.
        let dead: Vec<u32> = self
            .meters
            .iter()
            .filter(|(_, meter)| !connection.meter_alive(meter))
            .map(|(index, _)| *index)
            .collect();
        for index in dead {
            if let Some(meter) = self.meters.remove(&index) {
                connection.close_meter(meter);
            }
        }
        let mut wanted: Vec<u32> = data
            .groups
            .iter()
            .flat_map(|g| g.members.iter().map(|m| m.control.index))
            .collect();
        wanted.sort_unstable();
        let mut running: Vec<u32> = self.meters.keys().copied().collect();
        running.sort_unstable();
        let (start, stop) = pulse::reconcile(&running, &wanted);
        for index in stop {
            if let Some(meter) = self.meters.remove(&index) {
                connection.close_meter(meter);
            }
        }
        for index in start {
            let cell = self.cells.entry(index).or_default().clone();
            if let Some(meter) = connection.open_meter(index, &source, cell) {
                self.meters.insert(index, meter);
            }
        }
    }
    /// The UI shows (or hides) the level bars.
    pub(super) fn set_metering(&mut self, on: bool) {
        self.metering = on;
        self.sync_meters();
    }

    /// Rows of the streams on the default sink.
    fn build_groups(
        &mut self,
        sink_index: u32,
        sink_name: &str,
        inputs: Vec<InputData>,
    ) -> Vec<Group<Input>> {
        let members: Vec<Member<Input>> = inputs
            .into_iter()
            .filter(|i| pulse::on_default_sink(i.sink, sink_index) && i.has_volume)
            .map(|input| {
                let described = pulse::describe(&input.props, input.index);
                let cell = self.cells.entry(input.index).or_default().clone();
                Member {
                    instance: input.index.to_string(),
                    pid: described.pid,
                    system: described.system,
                    path: described.path,
                    session_id: String::new(),
                    display: described.display,
                    name: described.name,
                    volume: pulse::raw_to_percent(input.volume.max().0),
                    muted: input.muted,
                    icon: app_icon(&described.icons),
                    control: Input {
                        index: input.index,
                        volume: input.volume,
                        peak: PeakReader::new(cell),
                    },
                }
            })
            .collect();
        let groups = groups(sink_name, members);
        let live: Vec<u32> = groups
            .iter()
            .flat_map(|g| g.members.iter().map(|m| m.control.index))
            .collect();
        self.cells.retain(|index, _| live.contains(index));
        groups
    }
    fn master_row(sink: &SinkData) -> AudioRow {
        AudioRow {
            id: format!("{}|master", sink.name),
            name: "Standardausgabegerät".into(),
            volume: pulse::raw_to_percent(sink.volume.max().0),
            muted: sink.muted,
            icon: None,
        }
    }

    /// Full reading: connects when needed, then reads the device and its streams.
    fn rediscover(&mut self) {
        // Running meters stay (they follow the stream index) unless the device or the
        // connection changes.
        let previous = self.data.take().map(|d| d.sink.name);
        if !self.connection.as_mut().is_some_and(Connection::ready) {
            self.drop_connection();
            match Connection::open(self.events.as_ref()) {
                Ok(connection) => self.connection = Some(connection),
                Err(error) => {
                    self.failure = error;
                    return;
                }
            }
        }
        let Some(connection) = self.connection.as_mut() else {
            return;
        };
        let read = connection.sink().and_then(|sink| {
            sink.map(|s| connection.inputs().map(|i| (s, i)))
                .transpose()
        });
        match read {
            Ok(Some((sink, inputs))) => {
                self.failure.clear();
                if previous.as_deref() != Some(sink.name.as_str()) {
                    self.close_meters();
                }
                let groups = self.build_groups(sink.index, &sink.name, inputs);
                self.data = Some(Data {
                    master: Self::master_row(&sink),
                    sink,
                    groups,
                });
                self.sync_meters();
            }
            Ok(None) => {
                self.failure = "Kein Standardausgabegerät verfügbar.".into();
                self.close_meters();
            }
            Err(error) => {
                self.failure = error;
                // The connection is suspect: start over on the next reading.
                self.drop_connection();
            }
        }
    }
    /// Re-reads only what the flags name; the device stays.
    fn partial(&mut self, dirty: Dirty) -> Result<(), String> {
        let connection = self
            .connection
            .as_mut()
            .ok_or_else(|| pulse::unavailable("Verbindung getrennt"))?;
        let sink = if dirty.has(Dirty::ENDPOINT) {
            Some(connection.sink()?)
        } else {
            None
        };
        let inputs = if dirty.has(Dirty::SESSIONS) || dirty.has(Dirty::VALUES) {
            Some(connection.inputs()?)
        } else {
            None
        };
        let data = self
            .data
            .as_mut()
            .ok_or_else(|| pulse::unavailable("Kein Gerät"))?;
        if let Some(sink) = sink {
            match sink {
                // Same device: only volume, mute or description moved.
                Some(sink) if sink.name == data.sink.name => {
                    data.master = Self::master_row(&sink);
                    data.sink = sink;
                }
                _ => return Err(pulse::unavailable("Gerät gewechselt")),
            }
        }
        if let Some(inputs) = inputs {
            let (index, name) = (data.sink.index, data.sink.name.clone());
            let groups = self.build_groups(index, &name, inputs);
            if let Some(data) = self.data.as_mut() {
                data.groups = groups;
            }
            self.sync_meters();
        }
        Ok(())
    }
    /// Apply pending dirty flags, reading only what changed.
    fn sync(&mut self) {
        let dirty = self.dirty.take();
        if dirty.is_empty() {
            return;
        }
        if dirty.has(Dirty::REDISCOVER) || self.data.is_none() || self.connection.is_none() {
            self.rediscover();
            return;
        }
        if let Err(error) = self.partial(dirty) {
            log::warn!("Audio-Teilaktualisierung fehlgeschlagen, vollständige Erkennung: {error}");
            self.rediscover();
        }
    }
    fn snapshot(&self) -> AudioSnapshot {
        match &self.data {
            Some(data) => AudioSnapshot {
                master: Some(data.master.clone()),
                sessions: data.groups.iter().map(|g| g.row.clone()).collect(),
                device: if data.sink.description.is_empty() {
                    data.sink.name.clone()
                } else {
                    data.sink.description.clone()
                },
                status: String::new(),
            },
            None => AudioSnapshot {
                status: self.failure.clone(),
                ..Default::default()
            },
        }
    }
    pub(super) fn refresh(&mut self) -> AudioSnapshot {
        self.sync();
        self.snapshot()
    }
    /// Raw peak per app row from the streams known at the last refresh.
    pub(super) fn peaks(&self) -> Vec<(String, f32)> {
        self.data
            .as_ref()
            .map(|data| group_peaks(&data.groups))
            .unwrap_or_default()
    }
    pub(super) fn write(&mut self, command: AudioCommand) -> Result<(), String> {
        // Apply pending changes first: a queued ID never targets a stale device or stream.
        self.sync();
        let (id, volume, mute) = match command {
            AudioCommand::SetVolume { id, value } => (id, Some(normalized(value)), None),
            AudioCommand::SetMute { id, muted } => (id, None, Some(muted)),
            _ => return Ok(()),
        };
        let (Some(data), Some(connection)) = (self.data.as_ref(), self.connection.as_mut()) else {
            return Err("Kein Standardausgabegerät verfügbar.".into());
        };
        if id == data.master.id {
            self.dirty.insert(Dirty::ENDPOINT);
            let write = match (volume, mute) {
                (Some(value), _) => Write::Volume(scaled(&data.sink.volume, value)),
                (None, muted) => Write::Mute(muted.unwrap_or(false)),
            };
            connection.write(Target::Sink(data.sink.index), write)
        } else {
            self.dirty.insert(Dirty::VALUES);
            apply_group(&data.groups, &id, |input| {
                let write = match (volume, mute) {
                    (Some(value), _) => Write::Volume(scaled(&input.volume, value)),
                    (None, muted) => Write::Mute(muted.unwrap_or(false)),
                };
                connection.write(Target::Input(input.index), write)
            })
        }
    }
}

pub(super) fn diagnose() -> AudioSnapshot {
    match Backend::new(None) {
        Ok(mut backend) => backend.refresh(),
        Err(status) => AudioSnapshot {
            status,
            ..Default::default()
        },
    }
}
