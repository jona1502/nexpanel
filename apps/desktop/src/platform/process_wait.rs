//! Waiting for another process to end (`--wait-pid`, the restarted updater). The loop and the
//! `/proc/<pid>/stat` parsing are pure, so the tests run on every host; the liveness probe
//! behind them is Linux specific and lives in `linux.rs`.
use std::time::{Duration, Instant};

/// Delay between two probes.
pub const POLL: Duration = Duration::from_millis(25);

/// The state letter of a `/proc/<pid>/stat` line (`pid (comm) S ...`). The command name may
/// contain spaces and parentheses, so the state follows the *last* closing parenthesis.
pub fn stat_state(stat: &str) -> Option<char> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.trim_start().chars().next()
}

/// A zombie has ended, it only waits for its parent to collect the exit status; `x`/`X` is dead.
pub fn is_gone_state(state: char) -> bool {
    matches!(state, 'Z' | 'X' | 'x')
}

/// Polls `alive` until it says no or `timeout` has passed. True when the process is gone.
/// `alive` is probed at least once, also with a zero timeout.
pub fn wait_until_gone(
    timeout: Duration,
    poll: Duration,
    mut alive: impl FnMut() -> bool,
    mut sleep: impl FnMut(Duration),
) -> bool {
    let start = Instant::now();
    loop {
        if !alive() {
            return true;
        }
        let left = timeout.saturating_sub(start.elapsed());
        if left.is_zero() {
            return false;
        }
        sleep(poll.min(left));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn the_state_follows_the_last_parenthesis() {
        assert_eq!(stat_state("1234 (nexpanel) S 1 1234 1234 0"), Some('S'));
        assert_eq!(stat_state("77 (a b) (c) Z 1 77"), Some('Z'));
        assert_eq!(stat_state("5 (x) R"), Some('R'));
        assert_eq!(stat_state("garbage"), None);
        assert_eq!(stat_state("5 (x)"), None);
        assert_eq!(stat_state(""), None);
    }

    #[test]
    fn zombies_and_dead_processes_count_as_gone() {
        for state in ['Z', 'X', 'x'] {
            assert!(is_gone_state(state), "{state}");
        }
        for state in ['R', 'S', 'D', 'T', 't', 'I'] {
            assert!(!is_gone_state(state), "{state}");
        }
    }

    #[test]
    fn a_process_that_ends_while_waiting_is_reported() {
        let probes = Cell::new(0);
        let sleeps = Cell::new(0);
        let gone = wait_until_gone(
            Duration::from_secs(60),
            POLL,
            || {
                probes.set(probes.get() + 1);
                probes.get() < 4
            },
            |_| sleeps.set(sleeps.get() + 1),
        );
        assert!(gone);
        assert_eq!((probes.get(), sleeps.get()), (4, 3));
    }

    #[test]
    fn a_missing_process_needs_no_wait_even_with_a_zero_timeout() {
        let gone = wait_until_gone(Duration::ZERO, POLL, || false, |_| panic!("no sleep"));
        assert!(gone);
    }

    #[test]
    fn a_running_process_times_out_with_one_probe_per_poll() {
        let probes = Cell::new(0);
        let slept = Cell::new(Duration::ZERO);
        let gone = wait_until_gone(
            Duration::ZERO,
            POLL,
            || {
                probes.set(probes.get() + 1);
                true
            },
            |d| slept.set(slept.get() + d),
        );
        assert!(!gone);
        assert_eq!(probes.get(), 1, "probed once, then gave up");
        assert_eq!(slept.get(), Duration::ZERO);
    }

    #[test]
    fn sleeps_never_overshoot_the_deadline() {
        let longest = Cell::new(Duration::ZERO);
        let gone = wait_until_gone(
            Duration::from_millis(60),
            Duration::from_secs(10),
            || true,
            |d| {
                longest.set(longest.get().max(d));
                std::thread::sleep(d);
            },
        );
        assert!(!gone);
        assert!(longest.get() <= Duration::from_millis(60));
    }
}
