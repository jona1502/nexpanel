//! Windows backend of the audio service (Core Audio).
use super::*;
use std::collections::{HashMap, HashSet};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{CloseHandle, HANDLE, PROPERTYKEY, S_OK},
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
            GetDIBits, GetObjectW, HBITMAP, HDC, ReleaseDC,
        },
        Media::Audio::{
            Endpoints::{
                IAudioEndpointVolume, IAudioEndpointVolumeCallback,
                IAudioEndpointVolumeCallback_Impl, IAudioMeterInformation,
            },
            *,
        },
        Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES,
        System::{
            Com::{
                StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
                *,
            },
            Threading::*,
        },
        UI::{
            Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW},
            WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO},
        },
    },
    core::{Interface, PCWSTR, PWSTR, Ref, implement},
};
struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
struct Allocation(PWSTR);
impl Allocation {
    fn string(self) -> String {
        unsafe { self.0.to_string().unwrap_or_default() }
    }
}
impl Drop for Allocation {
    fn drop(&mut self) {
        unsafe {
            CoTaskMemFree(Some(self.0.0.cast()));
        }
    }
}
struct Process(HANDLE);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
fn error(error: windows::core::Error) -> String {
    format!("Audio ist momentan nicht verfügbar: {error}")
}
/// Friendly endpoint name ("Lautsprecher (Realtek Audio)"); best effort.
fn device_name(device: &IMMDevice) -> String {
    unsafe {
        let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
            return String::new();
        };
        let Ok(mut value) = store.GetValue(&PKEY_Device_FriendlyName) else {
            return String::new();
        };
        let text = PropVariantToStringAlloc(&value)
            .map(|p| Allocation(p).string())
            .unwrap_or_default();
        let _ = PropVariantClear(&mut value);
        text
    }
}
fn process_path(pid: u32) -> Option<String> {
    let process =
        Process(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buffer = vec![0u16; 32768];
    let mut length = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// Owned GDI bitmap, deleted on drop.
struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { DeleteObject(self.0.into()) };
        }
    }
}
/// Owned icon handle, destroyed on drop.
struct Icon(HICON);
impl Drop for Icon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}
/// Screen DC, released on drop.
struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe { ReleaseDC(None, self.0) };
    }
}
/// Reads a bitmap as top-down 32-bit BGRA.
fn bitmap_bgra(dc: HDC, bitmap: HBITMAP, width: i32, height: i32) -> Option<Vec<u8>> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    (lines == height).then_some(pixels)
}
/// Extracts the shell icon of an executable as RGBA8; None on any failure.
fn extract_icon(path: &str, key: u64) -> Option<AppIcon> {
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    let mut info = SHFILEINFOW::default();
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if result == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let icon = Icon(info.hIcon);
    let mut icon_info = ICONINFO::default();
    unsafe { GetIconInfo(icon.0, &mut icon_info) }.ok()?;
    let color = Bitmap(icon_info.hbmColor);
    let mask = Bitmap(icon_info.hbmMask);
    if color.0.is_invalid() {
        return None; // monochrome icon, not worth special handling
    }
    let mut bm = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            color.0.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast()),
        )
    };
    let (w, h) = (bm.bmWidth, bm.bmHeight);
    if got == 0 || !(1..=128).contains(&w) || !(1..=128).contains(&h) {
        return None;
    }
    let dc = ScreenDc(unsafe { GetDC(None) });
    if dc.0.is_invalid() {
        return None;
    }
    let mut pixels = bitmap_bgra(dc.0, color.0, w, h)?;
    if pixels.chunks_exact(4).all(|p| p[3] == 0) {
        // Icon without alpha channel: opaque wherever the AND mask is 0.
        let mask_px = if mask.0.is_invalid() {
            None
        } else {
            bitmap_bgra(dc.0, mask.0, w, h)
        };
        for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
            let transparent = mask_px.as_ref().is_some_and(|m| m[i * 4] != 0);
            p[3] = if transparent { 0 } else { 255 };
        }
    }
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2); // BGRA -> RGBA
    }
    Some(AppIcon {
        key,
        width: w as u32,
        height: h as u32,
        rgba: pixels.into(),
    })
}
thread_local! {
    /// Per exe path; failures are cached too so a broken icon is not retried on every refresh.
    static ICONS: std::cell::RefCell<HashMap<String, Option<AppIcon>>> = Default::default();
}
fn app_icon(path: &str) -> Option<AppIcon> {
    let path = path.to_owned();
    ICONS.with(|cache| {
        cache
            .borrow_mut()
            .entry(path.clone())
            .or_insert_with(|| {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                path.to_lowercase().hash(&mut hasher);
                extract_icon(&path, hasher.finish())
            })
            .clone()
    })
}

// Callbacks run on foreign COM threads. They only send a tiny message to the
// worker; no COM calls, no locks, no allocation beyond the channel node.
fn notify(tx: &Sender<AudioCommand>, change: AudioChange) {
    let _ = tx.send(AudioCommand::Changed(change));
}
#[implement(IMMNotificationClient)]
struct DeviceEvents {
    tx: Sender<AudioCommand>,
}
impl IMMNotificationClient_Impl for DeviceEvents_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        notify(&self.tx, AudioChange::Device);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        notify(&self.tx, AudioChange::Device);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        notify(&self.tx, AudioChange::Device);
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        if default_change_relevant(flow == eRender, role == eMultimedia) {
            notify(&self.tx, AudioChange::Device);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}
#[implement(IAudioEndpointVolumeCallback)]
struct EndpointEvents {
    tx: Sender<AudioCommand>,
}
impl IAudioEndpointVolumeCallback_Impl for EndpointEvents_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        notify(&self.tx, AudioChange::Endpoint);
        Ok(())
    }
}
#[implement(IAudioSessionNotification)]
struct NewSessionEvents {
    tx: Sender<AudioCommand>,
}
impl IAudioSessionNotification_Impl for NewSessionEvents_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> windows::core::Result<()> {
        notify(&self.tx, AudioChange::Sessions);
        Ok(())
    }
}
#[implement(IAudioSessionEvents)]
struct SessionEvents {
    tx: Sender<AudioCommand>,
}
impl IAudioSessionEvents_Impl for SessionEvents_Impl {
    fn OnDisplayNameChanged(
        &self,
        _: &PCWSTR,
        _: *const windows::core::GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(
        &self,
        _: &PCWSTR,
        _: *const windows::core::GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(
        &self,
        _: f32,
        _: windows::core::BOOL,
        _: *const windows::core::GUID,
    ) -> windows::core::Result<()> {
        notify(&self.tx, AudioChange::SessionValues);
        Ok(())
    }
    fn OnChannelVolumeChanged(
        &self,
        _: u32,
        _: *const f32,
        _: u32,
        _: *const windows::core::GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(
        &self,
        _: *const windows::core::GUID,
        _: *const windows::core::GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _: AudioSessionState) -> windows::core::Result<()> {
        notify(&self.tx, AudioChange::Sessions);
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> windows::core::Result<()> {
        notify(&self.tx, AudioChange::Sessions);
        Ok(())
    }
}
/// A registered per-session callback; unregisters itself before the COM objects go away.
struct SessionReg {
    control: IAudioSessionControl,
    events: IAudioSessionEvents,
}
impl Drop for SessionReg {
    fn drop(&mut self) {
        // Fails harmlessly for sessions that were already disconnected.
        let _ = unsafe {
            self.control
                .UnregisterAudioSessionNotification(&self.events)
        };
    }
}

/// Per-session COM interfaces (never leave the worker thread).
pub(super) struct Session {
    volume: ISimpleAudioVolume,
    /// Missing on sessions that do not expose a meter.
    meter: Option<IAudioMeterInformation>,
}
impl PeakSource for Session {
    fn peak(&self) -> Option<f32> {
        unsafe { self.meter.as_ref()?.GetPeakValue() }.ok()
    }
}
struct State {
    id: String,
    endpoint: IAudioEndpointVolume,
    manager: IAudioSessionManager2,
    groups: Vec<Group<Session>>,
    master: AudioRow,
    device_name: String,
    skipped: usize,
    tx: Option<Sender<AudioCommand>>,
    endpoint_cb: Option<IAudioEndpointVolumeCallback>,
    session_cb: Option<IAudioSessionNotification>,
    sessions: HashMap<String, SessionReg>,
}
impl Drop for State {
    fn drop(&mut self) {
        // Unregister before the interfaces are released, so no callback can
        // outlive the objects it was registered on.
        self.sessions.clear();
        if let Some(cb) = self.session_cb.take() {
            let _ = unsafe { self.manager.UnregisterSessionNotification(&cb) };
        }
        if let Some(cb) = self.endpoint_cb.take() {
            let _ = unsafe { self.endpoint.UnregisterControlChangeNotify(&cb) };
        }
    }
}
impl State {
    fn build(
        enumerator: &IMMDeviceEnumerator,
        tx: Option<&Sender<AudioCommand>>,
    ) -> windows::core::Result<State> {
        unsafe {
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let id = Allocation(device.GetId()?).string();
            let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            // Quirk: session notifications may not fire unless the enumerator was requested once.
            let _ = manager.GetSessionEnumerator();
            let mut state = State {
                device_name: device_name(&device),
                master: AudioRow {
                    id: format!("{id}|master"),
                    name: "Standardausgabegerät".into(),
                    volume: 0,
                    muted: false,
                    icon: None,
                },
                id,
                endpoint,
                manager,
                groups: Vec::new(),
                skipped: 0,
                tx: tx.cloned(),
                endpoint_cb: None,
                session_cb: None,
                sessions: HashMap::new(),
            };
            if let Some(tx) = tx {
                let cb: IAudioEndpointVolumeCallback = EndpointEvents { tx: tx.clone() }.into();
                match state.endpoint.RegisterControlChangeNotify(&cb) {
                    Ok(()) => state.endpoint_cb = Some(cb),
                    Err(e) => log::warn!("Master-Lautstärke-Events nicht verfügbar: {e}"),
                }
                let cb: IAudioSessionNotification = NewSessionEvents { tx: tx.clone() }.into();
                match state.manager.RegisterSessionNotification(&cb) {
                    Ok(()) => state.session_cb = Some(cb),
                    Err(e) => log::warn!("Sitzungs-Events nicht verfügbar: {e}"),
                }
            }
            state.reenumerate()?;
            state.reread_master()?;
            Ok(state)
        }
    }
    fn reread_master(&mut self) -> windows::core::Result<()> {
        unsafe {
            self.master.volume = percent(self.endpoint.GetMasterVolumeLevelScalar()?);
            self.master.muted = self.endpoint.GetMute()?.as_bool();
        }
        Ok(())
    }
    /// Cheap path: existing sessions only changed volume or mute.
    fn reread_values(&mut self) -> windows::core::Result<()> {
        for group in &mut self.groups {
            for member in &mut group.members {
                unsafe {
                    member.volume = percent(member.control.volume.GetMasterVolume()?);
                    member.muted = member.control.volume.GetMute()?.as_bool();
                }
            }
            recompute(group);
        }
        Ok(())
    }
    fn reenumerate(&mut self) -> windows::core::Result<()> {
        unsafe {
            let sessions = self.manager.GetSessionEnumerator()?;
            let mut members = Vec::new();
            let mut controls = Vec::new();
            let mut skipped = 0;
            for index in 0..sessions.GetCount()? {
                let result = (|| -> windows::core::Result<
                    Option<(Member<Session>, IAudioSessionControl)>,
                > {
                    let control = sessions.GetSession(index)?;
                    if control.GetState()? == AudioSessionStateExpired {
                        return Ok(None);
                    }
                    let extended: IAudioSessionControl2 = control.cast()?;
                    let volume: ISimpleAudioVolume = control.cast()?;
                    let meter: Option<IAudioMeterInformation> = control.cast().ok();
                    let instance =
                        Allocation(extended.GetSessionInstanceIdentifier()?).string();
                    if instance.is_empty() {
                        return Ok(None);
                    }
                    let system = extended.IsSystemSoundsSession() == S_OK;
                    let pid = extended.GetProcessId()?;
                    let display = control
                        .GetDisplayName()
                        .map(|s| Allocation(s).string())
                        .unwrap_or_default();
                    let path = if system { None } else { process_path(pid) };
                    let session_id = extended
                        .GetSessionIdentifier()
                        .map(|s| Allocation(s).string())
                        .unwrap_or_default();
                    let icon = path.as_deref().and_then(app_icon);
                    let host = path.as_deref().is_some_and(is_store_host);
                    let from_process = path
                        .as_deref()
                        .and_then(|p| std::path::Path::new(p).file_stem())
                        .map(|s| s.to_string_lossy().into_owned())
                        .filter(|s| !s.is_empty());
                    let shown = (!display.trim().is_empty()).then(|| display.clone());
                    let name = if host { shown.clone().or(from_process) } else { from_process.or(shown) }
                        .unwrap_or_else(|| format!("Anwendung {pid}"));
                    Ok(Some((
                        Member {
                            instance,
                            pid,
                            system,
                            path,
                            session_id,
                            display,
                            name,
                            volume: percent(volume.GetMasterVolume()?),
                            muted: volume.GetMute()?.as_bool(),
                            icon,
                            control: Session { volume, meter },
                        },
                        control,
                    )))
                })();
                match result {
                    Ok(Some((member, control))) => {
                        members.push(member);
                        controls.push(control);
                    }
                    Ok(None) => {}
                    Err(_) => skipped += 1,
                }
            }
            // Keep per-session event registrations in sync with the live sessions.
            if let Some(tx) = &self.tx {
                let live: HashSet<&str> = members.iter().map(|m| m.instance.as_str()).collect();
                self.sessions
                    .retain(|instance, _| live.contains(instance.as_str()));
                for (member, control) in members.iter().zip(controls) {
                    if self.sessions.contains_key(&member.instance) {
                        continue;
                    }
                    let events: IAudioSessionEvents = SessionEvents { tx: tx.clone() }.into();
                    match control.RegisterAudioSessionNotification(&events) {
                        Ok(()) => {
                            self.sessions
                                .insert(member.instance.clone(), SessionReg { control, events });
                        }
                        Err(e) => log::warn!("Sitzungs-Events nicht registrierbar: {e}"),
                    }
                }
            }
            self.groups = groups(&self.id, members);
            self.skipped = skipped;
        }
        Ok(())
    }
}

pub(super) struct Backend {
    // Field order is drop order: state (unregisters its callbacks) first, COM last.
    state: Option<State>,
    failure: String,
    dirty: Dirty,
    tx: Option<Sender<AudioCommand>>,
    client: Option<IMMNotificationClient>,
    enumerator: IMMDeviceEnumerator,
    _com: Com,
}
impl Drop for Backend {
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            let _ = unsafe {
                self.enumerator
                    .UnregisterEndpointNotificationCallback(&client)
            };
        }
        self.state = None;
    }
}
impl Backend {
    /// `events`: channel the COM callbacks signal on. `None` = read-only diagnostics.
    pub(super) fn new(events: Option<Sender<AudioCommand>>) -> Result<Self, String> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.map_err(error)?;
        let com = Com;
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(error)?;
        let mut client = None;
        if let Some(tx) = &events {
            let cb: IMMNotificationClient = DeviceEvents { tx: tx.clone() }.into();
            match unsafe { enumerator.RegisterEndpointNotificationCallback(&cb) } {
                Ok(()) => client = Some(cb),
                Err(e) => log::warn!("Geräte-Events nicht verfügbar: {e}"),
            }
        }
        Ok(Self {
            state: None,
            failure: String::new(),
            dirty: Dirty::ALL,
            tx: events,
            client,
            enumerator,
            _com: com,
        })
    }
    pub(super) fn mark(&mut self, dirty: Dirty) {
        self.dirty.insert(dirty);
    }
    fn rediscover(&mut self) {
        // Drop the old state first: unregisters its callbacks.
        self.state = None;
        match State::build(&self.enumerator, self.tx.as_ref()) {
            Ok(state) => {
                self.failure.clear();
                self.state = Some(state);
            }
            Err(e) => self.failure = error(e),
        }
    }
    /// Apply pending dirty flags, reading only what changed.
    fn sync(&mut self) {
        let dirty = self.dirty.take();
        if dirty.is_empty() {
            return;
        }
        let Some(state) = self
            .state
            .as_mut()
            .filter(|_| !dirty.has(Dirty::REDISCOVER))
        else {
            self.rediscover();
            return;
        };
        let result = (|| {
            if dirty.has(Dirty::SESSIONS) {
                state.reenumerate()?;
            } else if dirty.has(Dirty::VALUES) {
                state.reread_values()?;
            }
            if dirty.has(Dirty::ENDPOINT) {
                state.reread_master()?;
            }
            Ok::<(), windows::core::Error>(())
        })();
        if let Err(e) = result {
            log::warn!("Audio-Teilaktualisierung fehlgeschlagen, vollständige Erkennung: {e}");
            self.rediscover();
        }
    }
    fn snapshot(&self) -> AudioSnapshot {
        match &self.state {
            Some(state) => AudioSnapshot {
                master: Some(state.master.clone()),
                sessions: state.groups.iter().map(|g| g.row.clone()).collect(),
                device: state.device_name.clone(),
                status: if state.skipped == 0 {
                    String::new()
                } else {
                    format!(
                        "{} Audio-Sitzung(en) konnten nicht gelesen werden.",
                        state.skipped
                    )
                },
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
    /// Core Audio meters are read on demand: nothing to start or stop.
    pub(super) fn set_metering(&mut self, _: bool) {}
    /// Raw peak per app row from the sessions known at the last refresh.
    pub(super) fn peaks(&self) -> Vec<(String, f32)> {
        self.state
            .as_ref()
            .map(|state| group_peaks(&state.groups))
            .unwrap_or_default()
    }
    pub(super) fn write(&mut self, command: AudioCommand) -> Result<(), String> {
        // Apply pending changes first: a queued ID never targets a stale endpoint or session.
        self.sync();
        let state = self
            .state
            .as_ref()
            .ok_or("Kein Standardausgabegerät verfügbar.")?;
        let (id, volume, mute) = match command {
            AudioCommand::SetVolume { id, value } => (id, Some(normalized(value)), None),
            AudioCommand::SetMute { id, muted } => (id, None, Some(muted)),
            _ => return Ok(()),
        };
        if id == state.master.id {
            self.dirty.insert(Dirty::ENDPOINT);
            unsafe {
                if let Some(value) = volume {
                    state
                        .endpoint
                        .SetMasterVolumeLevelScalar(f32::from(value) / 100., std::ptr::null())
                } else {
                    state
                        .endpoint
                        .SetMute(mute.unwrap_or(false), std::ptr::null())
                }
            }
            .map_err(error)
        } else {
            self.dirty.insert(Dirty::VALUES);
            apply_group(&state.groups, &id, |control| {
                unsafe {
                    if let Some(value) = volume {
                        control
                            .volume
                            .SetMasterVolume(f32::from(value) / 100., std::ptr::null())
                    } else {
                        control
                            .volume
                            .SetMute(mute.unwrap_or(false), std::ptr::null())
                    }
                }
                .map_err(error)
            })
        }
    }
}
fn percent(value: f32) -> u8 {
    (value.clamp(0., 1.) * 100.).round() as u8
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
