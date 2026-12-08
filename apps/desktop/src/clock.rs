//! Time sources for the timer tools.
//!
//! Decision: countdown and stopwatch run on a *monotonic* clock that keeps counting during
//! standby/hibernate (`QueryInterruptTime`, 100 ns units since boot, includes sleep; the
//! `Unbiased` variant would exclude it, and `std::time::Instant` is not guaranteed to count
//! sleep on Windows, so it is only the fallback for other systems; on Linux `CLOCK_BOOTTIME`
//! plays the role of `QueryInterruptTime`). Wall-clock jumps (manual change,
//! NTP, DST/timezone fiddling) therefore never change a running timer. The wall clock is only
//! sampled to *detect and log* such jumps (`DriftDetector`). Timer state is not persisted over
//! restarts, so no wall-clock deadline is stored.

use std::cell::Cell;
use std::time::{SystemTime, UNIX_EPOCH};

/// Wall/monotonic divergence between two samples above which a jump is reported.
pub const DRIFT_THRESHOLD_MS: i64 = 2_000;

/// Monotonic milliseconds, standby time included. Origin is arbitrary.
#[cfg(windows)]
pub fn mono_ms() -> u64 {
    // SAFETY: plain call without arguments; returns 100 ns units.
    unsafe { windows::Win32::System::WindowsProgramming::QueryInterruptTime() / 10_000 }
}
/// Linux: `CLOCK_BOOTTIME` counts suspend too; `CLOCK_MONOTONIC` (what `Instant` reads) stops
/// while the machine sleeps, which would let a countdown run late after resume.
#[cfg(target_os = "linux")]
pub fn mono_ms() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a valid, writable timespec for the duration of the call.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) } == 0 {
        return timespec_ms(now.tv_sec, now.tv_nsec);
    }
    // Cannot happen on a kernel with CLOCK_BOOTTIME (2.6.39); keeps the timers alive anyway.
    instant_ms()
}
#[cfg(not(any(windows, target_os = "linux")))]
pub fn mono_ms() -> u64 {
    instant_ms()
}
/// Milliseconds since the first call, from `Instant` (not suspend-safe on Linux).
#[cfg(not(windows))]
fn instant_ms() -> u64 {
    use std::{sync::OnceLock, time::Instant};
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}
/// `struct timespec` fields (`time_t`/`c_long`, 32 or 64 bit) to milliseconds; a negative or
/// overflowing value saturates.
#[cfg(any(target_os = "linux", test))]
fn timespec_ms(secs: impl Into<i64>, nanos: impl Into<i64>) -> u64 {
    let ms = secs
        .into()
        .saturating_mul(1_000)
        .saturating_add(nanos.into().clamp(0, 999_999_999) / 1_000_000);
    ms.max(0) as u64
}

/// Wall clock as epoch milliseconds (can jump).
pub fn wall_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

/// Compares wall and monotonic progress between consecutive samples.
#[derive(Debug, Default)]
pub struct DriftDetector {
    last: Cell<Option<(u64, u64)>>,
}
impl DriftDetector {
    /// Returns the wall-clock jump in ms (positive = forward) if wall time advanced more
    /// or less than monotonic time by over `DRIFT_THRESHOLD_MS` since the previous sample.
    pub fn sample(&self, wall: u64, mono: u64) -> Option<i64> {
        let prev = self.last.replace(Some((wall, mono)))?;
        let wall_delta = wall as i64 - prev.0 as i64;
        let mono_delta = mono as i64 - prev.1 as i64;
        let jump = wall_delta - mono_delta;
        (jump.abs() > DRIFT_THRESHOLD_MS).then_some(jump)
    }

    /// Samples the real clocks and logs a detected jump.
    pub fn check(&self) {
        if let Some(jump) = self.sample(wall_ms(), mono_ms()) {
            log::warn!(
                "Systemuhr sprang um {jump} ms; Timer folgt der monotonen Uhr und bleibt unverändert"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time_tools::{Countdown, Stopwatch};

    #[test]
    fn steady_clocks_and_sleep_are_no_drift() {
        let d = DriftDetector::default();
        assert_eq!(d.sample(1_000_000, 500), None, "first sample is baseline");
        assert_eq!(d.sample(1_000_200, 700), None);
        // Standby: both clocks advance by an hour.
        assert_eq!(d.sample(1_000_200 + 3_600_000, 700 + 3_600_000), None);
        // Small NTP slew below threshold.
        assert_eq!(d.sample(4_600_200 + 200 + 1_500, 3_600_700 + 200), None);
    }

    #[test]
    fn forward_and_backward_jumps_are_reported() {
        let d = DriftDetector::default();
        d.sample(1_000_000, 0);
        assert_eq!(d.sample(1_000_200 + 3_600_000, 200), Some(3_600_000));
        assert_eq!(d.sample(1_000_400 + 3_600_000 - 60_000, 400), Some(-60_000));
        assert_eq!(d.sample(1_000_600 + 3_600_000 - 60_000, 600), None);
    }

    #[test]
    fn timers_ignore_wall_clock_jumps() {
        // Timers only ever see the monotonic value; wall jumps cannot reach them.
        let mut c = Countdown::new(10_000).unwrap();
        let mut s = Stopwatch::default();
        let (mono0, wall0) = (5_000u64, 1_700_000_000_000u64);
        c.start(mono0);
        s.start(mono0);
        let d = DriftDetector::default();
        d.sample(wall0, mono0);
        // 4 s later monotonic, wall clock set back one day.
        let (mono1, wall1) = (mono0 + 4_000, wall0 - 86_400_000);
        assert!(d.sample(wall1, mono1).is_some());
        assert_eq!(c.remaining_ms(mono1), 6_000);
        assert_eq!(s.elapsed_ms(mono1), 4_000);
        assert!(!c.poll_expired(mono1));
        // Standby counts: monotonic includes it, expiry fires exactly once on resume.
        let mono2 = mono0 + 3_600_000;
        assert!(c.poll_expired(mono2));
        assert!(!c.poll_expired(mono2 + 1));
    }

    #[test]
    fn real_monotonic_clock_does_not_go_backwards() {
        let a = mono_ms();
        assert!(mono_ms() >= a);
    }

    #[test]
    fn timespec_converts_to_whole_milliseconds() {
        assert_eq!(timespec_ms(0, 0), 0);
        assert_eq!(
            timespec_ms(1, 999_999),
            1_000,
            "sub-millisecond part is dropped"
        );
        assert_eq!(timespec_ms(3_600, 250_000_000), 3_600_250);
        assert_eq!(timespec_ms(-5, 0), 0);
        assert_eq!(timespec_ms(i64::MAX, 0), i64::MAX as u64);
    }

    /// `CLOCK_BOOTTIME` is `CLOCK_MONOTONIC` plus the time spent suspended, so it never reads
    /// less; reading MONOTONIC first makes the comparison race-free.
    #[cfg(target_os = "linux")]
    #[test]
    fn boottime_is_not_behind_the_monotonic_clock() {
        let mut monotonic = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: valid, writable timespec.
        let status = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut monotonic) };
        assert_eq!(status, 0);
        let floor = timespec_ms(monotonic.tv_sec, monotonic.tv_nsec);
        assert!(mono_ms() >= floor);
        assert!(mono_ms() > 0);
    }
}
