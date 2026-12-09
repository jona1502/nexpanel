//! Native resources live exclusively on the worker. Dxva2 has no cancellation deadline.
use super::{DisplayCommand, DisplayDevice, DisplaySnapshot};
use std::{
    collections::BTreeMap,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};
fn native_value(min: u32, max: u32, value: u8) -> u32 {
    if max <= min {
        return min;
    }
    min + ((u64::from(max - min) * u64::from(value.min(100)) + 50) / 100) as u32
}
fn percentage(min: u32, max: u32, value: u32) -> u8 {
    if max <= min {
        return 0;
    }
    ((u64::from(value.clamp(min, max) - min) * 100 + u64::from(max - min) / 2)
        / u64::from(max - min)) as u8
}
#[cfg_attr(not(windows), allow(dead_code))]
fn identity(value: &str) -> String {
    let s = value
        .trim_start_matches(r"\\?\")
        .replace('#', r"\")
        .to_ascii_lowercase();
    let s = s.split(r"\{").next().unwrap_or(&s);
    s.strip_suffix("_0").unwrap_or(s).to_owned()
}
fn queue(
    pending: &mut BTreeMap<String, u8>,
    devices: &[DisplayDevice],
    command: DisplayCommand,
) -> Result<(), String> {
    match command {
        DisplayCommand::SetBrightness { id, value } => {
            if !devices.iter().any(|d| d.id == id && d.brightness.is_some()) {
                return Err(format!("Monitor nicht verfügbar oder entfernt: {id}"));
            }
            pending.insert(id, value.min(100));
        }
        DisplayCommand::SetLinkedBrightness(value) => {
            for d in devices.iter().filter(|d| d.brightness.is_some()) {
                pending.insert(d.id.clone(), value.min(100));
            }
        }
        _ => (),
    }
    Ok(())
}
/// Safety net only: hotplug arrives as `TopologyChanged` from `WM_DISPLAYCHANGE`.
fn poll_interval(active: bool) -> Duration {
    Duration::from_secs(if active { 30 } else { 60 })
}
/// Bursts of change messages (one per monitor/mode) collapse into a single refresh.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// Retry delay after a failed write, so a stale status does not wait for the safety poll.
const RETRY_DELAY: Duration = Duration::from_secs(2);
/// A monitor that is still waking up often fails the first DDC probe; probe once more later.
const WAKE_REPROBE: Duration = Duration::from_secs(3);
/// Minimum wait before a failed command (monitor removed/unsupported) may trigger a rediscovery.
const QUEUE_BACKOFF: Duration = Duration::from_secs(5);
/// Whether any monitor currently has no brightness control.
fn lacks_control(devices: &[DisplayDevice]) -> bool {
    devices.iter().any(|d| d.brightness.is_none())
}
/// Retry deadline: an already pending (earlier) deadline is kept, so a stream of failing
/// commands neither pushes it out nor causes immediate rediscoveries.
fn schedule_retry(current: Option<Instant>, now: Instant, delay: Duration) -> Option<Instant> {
    let new = now + delay;
    Some(current.map_or(new, |c| c.min(new)))
}
fn left(deadline: Option<Instant>, now: Instant) -> Option<Duration> {
    deadline.map(|d| d.saturating_duration_since(now))
}
fn due(deadline: Option<Instant>, now: Instant) -> bool {
    deadline.is_some_and(|d| now >= d)
}
/// How long the worker may sleep: until the safety poll or a debounce deadline, whichever is first.
fn wait_timeout(since_poll: Duration, active: bool, debounce_left: Option<Duration>) -> Duration {
    let poll_left = poll_interval(active).saturating_sub(since_poll);
    debounce_left.map_or(poll_left, |d| d.min(poll_left))
}
/// Whether a refresh should read brightness values from the monitors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// Panel hidden: nobody looks at the values.
    Skip,
    /// Panel visible: re-read when the last read is older than 30 s.
    IfStale,
    /// Panel just became visible: values may have changed meanwhile.
    Now,
}
fn read_mode(active: bool, activated: bool) -> Read {
    match (active, activated) {
        (true, true) => Read::Now,
        (true, false) => Read::IfStale,
        _ => Read::Skip,
    }
}
/// Returns immediately; send Shutdown without joining from the UI thread.
pub fn spawn() -> (
    Sender<DisplayCommand>,
    Receiver<DisplaySnapshot>,
    crate::logging::CrashFlag,
) {
    let (tx, rx) = mpsc::channel();
    let (out, snap) = mpsc::channel();
    let crashed = crate::logging::CrashFlag::default();
    crate::logging::spawn_worker("display", &crashed, move || run(rx, out));
    (tx, snap, crashed)
}
/// Read-only discovery; call on a background thread, never the UI thread.
pub fn diagnose() -> DisplaySnapshot {
    let mut backend = native::Backend::new();
    backend.discover();
    backend.snapshot.clone()
}
fn run(rx: Receiver<DisplayCommand>, out: Sender<DisplaySnapshot>) {
    let mut b = native::Backend::new();
    b.discover();
    let mut sent = b.snapshot.clone();
    log::info!(
        "Display-Erkennung: {} Monitor(e), regelbar: {}, Status: '{}'",
        b.snapshot.devices.len(),
        b.snapshot
            .devices
            .iter()
            .filter(|d| d.brightness.is_some())
            .count(),
        b.snapshot.status
    );
    if out.send(sent.clone()).is_err() {
        return;
    }
    let mut active = true;
    let mut last = Instant::now();
    let mut retry_at: Option<Instant> = None;
    let mut reprobe_at: Option<Instant> = None;
    let mut debounce: Option<Instant> = None;
    loop {
        let now = Instant::now();
        let wait = wait_timeout(
            last.elapsed(),
            active,
            [debounce, retry_at, reprobe_at]
                .into_iter()
                .filter_map(|d| left(d, now))
                .min(),
        );
        let first = rx.recv_timeout(wait);
        let mut commands = Vec::new();
        match first {
            Ok(c) => commands.push(c),
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(_) => (),
        };
        // Bound each drain so a continuous slider cannot starve shutdown/topology work.
        for _ in 0..255 {
            match rx.try_recv() {
                Ok(c) => commands.push(c),
                Err(_) => break,
            }
        }
        let mut pending = BTreeMap::new();
        let mut refresh = false;
        let mut activated = false;
        let mut error = None;
        for c in commands {
            match c {
                DisplayCommand::Shutdown => return,
                DisplayCommand::SetActive(v) => {
                    activated |= v && !active;
                    active = v;
                }
                DisplayCommand::TopologyChanged => {
                    debounce = Some(Instant::now() + DEBOUNCE);
                    // A newer event replaces a scheduled re-probe.
                    reprobe_at = None;
                }
                DisplayCommand::Refresh => refresh = true,
                c => {
                    if let Err(e) = queue(&mut pending, &b.snapshot.devices, c) {
                        // No immediate discovery per failed command: fail fast, retry later.
                        error = Some(e);
                        retry_at = schedule_retry(retry_at, Instant::now(), QUEUE_BACKOFF);
                    }
                }
            }
        }
        let now = Instant::now();
        let polled = last.elapsed() >= poll_interval(active);
        let settled = due(debounce, now);
        if settled {
            debounce = None;
        }
        let retry_due = due(retry_at, now);
        if retry_due {
            retry_at = None;
        }
        let reprobe_due = due(reprobe_at, now);
        if reprobe_due {
            reprobe_at = None;
        }
        let force = refresh || retry_due || reprobe_due;
        let needs_refresh = polled || settled || activated || force;
        if needs_refresh {
            b.refresh(force, read_mode(active, activated));
            last = Instant::now();
            // At most one re-probe per topology event (never re-armed by the re-probe itself).
            if settled && lacks_control(&b.snapshot.devices) {
                reprobe_at = Some(Instant::now() + WAKE_REPROBE);
            }
        }
        let changed = !pending.is_empty();
        for (id, value) in pending {
            if let Err(e) = b.write(&id, value) {
                log::warn!("Helligkeit schreiben fehlgeschlagen ({id}): {e}");
                error = Some(e);
            }
        }
        if let Some(e) = error {
            retry_at = schedule_retry(retry_at, Instant::now(), RETRY_DELAY);
            b.snapshot.status = e;
        }
        // Send only real changes; identical snapshots would just churn the UI.
        if (changed || needs_refresh) && b.snapshot != sent {
            if out.send(b.snapshot.clone()).is_err() {
                return;
            }
            sent = b.snapshot.clone();
        }
    }
}
/// Result of a successful DDC/CI brightness probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Probe {
    /// `GetMonitorBrightness` (high-level API) answered with a usable range.
    High { min: u32, current: u32, max: u32 },
    /// Only the raw VCP 0x10 read answered; range is `0..=max`.
    Vcp { current: u32, max: u32 },
}
/// Probe order: high-level first, VCP 0x10 only when the high-level result is missing or has no
/// range. Deliberately independent of `GetMonitorCapabilities` flags: many monitors omit
/// `MC_CAPS_BRIGHTNESS` although brightness works.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn choose_probe(
    high: Option<(u32, u32, u32)>,
    vcp: impl FnOnce() -> Option<(u32, u32)>,
) -> Option<Probe> {
    if let Some((min, current, max)) = high.filter(|(min, _, max)| max > min) {
        return Some(Probe::High { min, current, max });
    }
    vcp()
        .filter(|(_, max)| *max > 0)
        .map(|(current, max)| Probe::Vcp { current, max })
}
/// Runs `f` up to `attempts` times (transient DDC/CI failures right after wake or hotplug).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn retry<T>(
    attempts: u32,
    mut pause: impl FnMut(),
    mut f: impl FnMut() -> Option<T>,
) -> Option<T> {
    for i in 0..attempts {
        if i > 0 {
            pause();
        }
        if let Some(v) = f() {
            return Some(v);
        }
    }
    None
}
/// Row status for a probe result.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn probe_status(probe: Option<Probe>) -> &'static str {
    match probe {
        Some(_) => "DDC/CI",
        None => "DDC/CI: Monitor antwortet nicht (VCP 0x10)",
    }
}
/// High-level write first; on failure the raw VCP write. `vcp_only` skips the high-level call.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn write_with_fallback(
    vcp_only: bool,
    high: impl FnOnce() -> bool,
    vcp: impl FnOnce() -> bool,
) -> bool {
    (!vcp_only && high()) || vcp()
}
#[cfg(windows)]
#[path = "windows.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod native;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "stub.rs"]
mod native;
// Pure sysfs/backlight logic; tested on every system against a fake directory.
#[cfg(any(target_os = "linux", test))]
mod backlight;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probe_prefers_high_level_without_touching_vcp() {
        let p = choose_probe(Some((0, 50, 100)), || panic!("vcp must not be read"));
        assert_eq!(
            p,
            Some(Probe::High {
                min: 0,
                current: 50,
                max: 100
            })
        );
    }
    #[test]
    fn probe_falls_back_to_vcp_when_high_level_fails_or_has_no_range() {
        let vcp = Some(Probe::Vcp {
            current: 60,
            max: 100,
        });
        assert_eq!(choose_probe(None, || Some((60, 100))), vcp);
        assert_eq!(choose_probe(Some((0, 60, 0)), || Some((60, 100))), vcp);
    }
    #[test]
    fn probe_fails_when_nothing_usable_answers() {
        assert_eq!(choose_probe(None, || None), None);
        assert_eq!(choose_probe(None, || Some((5, 0))), None);
    }
    #[test]
    fn retry_stops_at_first_success_and_gives_up_after_attempts() {
        let (mut calls, mut pauses) = (0, 0);
        let r = retry(
            3,
            || pauses += 1,
            || {
                calls += 1;
                (calls == 2).then_some(calls)
            },
        );
        assert_eq!((r, calls, pauses), (Some(2), 2, 1));
        let (mut calls, mut pauses) = (0, 0);
        let r: Option<()> = retry(
            3,
            || pauses += 1,
            || {
                calls += 1;
                None
            },
        );
        assert_eq!((r, calls, pauses), (None, 3, 2));
    }
    #[test]
    fn status_text_names_the_reason() {
        assert_eq!(
            probe_status(Some(Probe::Vcp { current: 1, max: 2 })),
            "DDC/CI"
        );
        assert_eq!(
            probe_status(None),
            "DDC/CI: Monitor antwortet nicht (VCP 0x10)"
        );
    }
    #[test]
    fn write_falls_back_to_vcp_and_vcp_only_skips_high_level() {
        assert!(write_with_fallback(
            false,
            || true,
            || panic!("no fallback")
        ));
        assert!(write_with_fallback(false, || false, || true));
        assert!(!write_with_fallback(false, || false, || false));
        assert!(write_with_fallback(true, || panic!("skipped"), || true));
    }
    #[test]
    fn failed_commands_back_off_without_pushing_deadline() {
        let t0 = Instant::now();
        assert!(QUEUE_BACKOFF >= Duration::from_secs(5));
        let first = schedule_retry(None, t0, QUEUE_BACKOFF).unwrap();
        assert_eq!(first, t0 + QUEUE_BACKOFF);
        // Further failures during a drag keep the earlier deadline.
        let later = t0 + Duration::from_secs(1);
        assert_eq!(
            schedule_retry(Some(first), later, QUEUE_BACKOFF),
            Some(first)
        );
        // A shorter write retry may pull it forward, never back.
        assert_eq!(
            schedule_retry(Some(first), t0, RETRY_DELAY),
            Some(t0 + RETRY_DELAY)
        );
        assert!(!due(Some(first), t0 + Duration::from_secs(4)));
        assert!(due(Some(first), first));
        assert!(!due(None, first));
    }
    #[test]
    fn reprobe_only_when_a_monitor_lacks_control() {
        let mut d = devices();
        assert_eq!(lacks_control(&d), d.iter().any(|x| x.brightness.is_none()));
        for x in &mut d {
            x.brightness = Some(50);
        }
        assert!(!lacks_control(&d));
        d[0].brightness = None;
        assert!(lacks_control(&d));
        assert!(!lacks_control(&[]));
        assert!(WAKE_REPROBE > DEBOUNCE);
    }
    fn devices() -> Vec<DisplayDevice> {
        vec![
            DisplayDevice {
                id: "a".into(),
                name: "A".into(),
                brightness: Some(20),
                status: String::new(),
            },
            DisplayDevice {
                id: "b".into(),
                name: "B".into(),
                brightness: None,
                status: String::new(),
            },
        ]
    }
    #[test]
    fn safety_poll_is_slow_and_slower_when_hidden() {
        assert_eq!(poll_interval(true), Duration::from_secs(30));
        assert_eq!(poll_interval(false), Duration::from_secs(60));
    }
    #[test]
    fn worker_sleeps_until_next_deadline() {
        let s = Duration::from_secs;
        assert_eq!(wait_timeout(s(0), true, None), s(30));
        assert_eq!(wait_timeout(s(25), false, None), s(35));
        assert_eq!(wait_timeout(s(99), false, None), Duration::ZERO);
        assert_eq!(wait_timeout(s(0), true, Some(DEBOUNCE)), DEBOUNCE);
        assert_eq!(wait_timeout(s(29), true, Some(s(5))), s(1));
    }
    #[test]
    fn brightness_is_read_only_while_visible_and_once_on_show() {
        assert_eq!(read_mode(false, false), Read::Skip);
        assert_eq!(read_mode(true, false), Read::IfStale);
        assert_eq!(read_mode(true, true), Read::Now);
    }
    #[test]
    fn native_range_is_respected() {
        assert_eq!(native_value(30, 20, 25), 30);
        assert_eq!(native_value(20, 220, 25), 70);
        assert_eq!(native_value(20, 220, 255), 220);
        assert_eq!(percentage(20, 220, 70), 25);
        assert_eq!(percentage(20, 220, 999), 100);
    }
    #[test]
    fn pending_writes_keep_last_value_and_link_only_supported() {
        let mut p = BTreeMap::new();
        queue(&mut p, &devices(), DisplayCommand::SetLinkedBrightness(60)).unwrap();
        queue(
            &mut p,
            &devices(),
            DisplayCommand::SetBrightness {
                id: "a".into(),
                value: 90,
            },
        )
        .unwrap();
        assert_eq!(
            p.into_iter().collect::<Vec<_>>(),
            vec![("a".to_owned(), 90)]
        );
    }
    #[test]
    fn stale_id_is_recoverable() {
        assert!(
            queue(
                &mut BTreeMap::new(),
                &devices(),
                DisplayCommand::SetBrightness {
                    id: "removed".into(),
                    value: 1
                }
            )
            .is_err()
        );
    }
    #[test]
    fn wmi_identity_matches_target_path() {
        assert_eq!(
            identity(r"\\?\DISPLAY#ABC123#4&1&0&UID1#{guid}"),
            identity(r"DISPLAY\ABC123\4&1&0&UID1_0")
        );
    }
}
