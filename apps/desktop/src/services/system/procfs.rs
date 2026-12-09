//! Parsers for `/proc/stat` and `/proc/meminfo` (Linux CPU and RAM). Pure text in, numbers out,
//! so they are tested on every host with captured samples.
use super::CpuTimes;

/// Aggregate `cpu` line of `/proc/stat` (jiffies) in the `GetSystemTimes` layout:
/// `idle` = idle + iowait, `user` = user + nice (guest time is already inside user/nice),
/// `kernel` = system + irq + softirq + steal **plus idle**, as `cpu_percent` expects.
/// Kernels before 2.6.33 give only the first four fields; missing ones count as 0.
pub fn parse_cpu_times(stat: &str) -> Option<CpuTimes> {
    let line = stat
        .lines()
        .find(|line| line.split_whitespace().next() == Some("cpu"))?;
    let mut fields = line.split_whitespace().skip(1);
    let mut next = || fields.next().map(str::parse::<u64>);
    let user = next()?.ok()?;
    let nice = next()?.ok()?;
    let system = next()?.ok()?;
    let idle = next()?.ok()?;
    let mut rest = || next().and_then(Result::ok).unwrap_or(0);
    let (iowait, irq, softirq, steal) = (rest(), rest(), rest(), rest());
    let idle_total = idle.saturating_add(iowait);
    Some(CpuTimes {
        idle: idle_total,
        kernel: system
            .saturating_add(irq)
            .saturating_add(softirq)
            .saturating_add(steal)
            .saturating_add(idle_total),
        user: user.saturating_add(nice),
    })
}

/// `(total, available)` bytes from `/proc/meminfo`. `MemAvailable` (kernel 3.14+) is what the
/// system itself calls usable; older kernels fall back to free + buffers + cached.
pub fn parse_meminfo(text: &str) -> Option<(u64, u64)> {
    let (mut total, mut available, mut free, mut buffers, mut cached) = (None, None, 0, 0, 0);
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let mut parts = value.split_whitespace();
        let Some(Ok(number)) = parts.next().map(str::parse::<u64>) else {
            continue;
        };
        let bytes = match parts.next() {
            Some("kB") => number.saturating_mul(1024),
            None => number,
            Some(_) => continue,
        };
        match key {
            "MemTotal" => total = Some(bytes),
            "MemAvailable" => available = Some(bytes),
            "MemFree" => free = bytes,
            "Buffers" => buffers = bytes,
            "Cached" => cached = bytes,
            _ => {}
        }
    }
    let total = total.filter(|total| *total > 0)?;
    let available =
        available.unwrap_or_else(|| free.saturating_add(buffers).saturating_add(cached));
    Some((total, available.min(total)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::system::cpu_percent;

    const STAT: &str = "\
cpu  4705 356 584 3699 23 23 0 0 0 0
cpu0 1393 76 161 953 6 23 0 0 0 0
cpu1 3312 280 423 2746 17 0 0 0 0 0
intr 1462898 0 29 0
ctxt 2780455
btime 1700000000
";

    #[test]
    fn aggregate_cpu_line_maps_to_idle_kernel_user() {
        let t = parse_cpu_times(STAT).unwrap();
        assert_eq!(t.idle, 3699 + 23);
        assert_eq!(t.user, 4705 + 356);
        // system + irq + softirq + steal + idle
        assert_eq!(t.kernel, 584 + 23 + 3722);
        // kernel + user is every non-guest jiffy of the line.
        assert_eq!(t.kernel + t.user, 4705 + 356 + 584 + 3699 + 23 + 23);
    }

    #[test]
    fn per_core_lines_and_other_keys_are_not_the_aggregate() {
        assert_eq!(parse_cpu_times("cpu0 1 2 3 4 5 6 7 8\nintr 1\n"), None);
        assert_eq!(parse_cpu_times(""), None);
        assert_eq!(parse_cpu_times("btime 1\n"), None);
    }

    #[test]
    fn old_kernel_with_four_fields_and_steal_are_handled() {
        let old = parse_cpu_times("cpu  10 20 30 40\n").unwrap();
        assert_eq!(
            old,
            CpuTimes {
                idle: 40,
                kernel: 30 + 40,
                user: 30
            }
        );
        let steal = parse_cpu_times("cpu  1 0 1 1 0 0 0 5 0 0\n").unwrap();
        assert_eq!(steal.kernel, 1 + 5 + 1, "steal counts as busy");
    }

    #[test]
    fn malformed_cpu_lines_are_rejected() {
        assert_eq!(parse_cpu_times("cpu  1 2 3\n"), None, "too few fields");
        assert_eq!(parse_cpu_times("cpu  a b c d\n"), None);
        assert_eq!(parse_cpu_times("cpu\n"), None);
    }

    #[test]
    fn two_readings_give_the_busy_share() {
        let before = parse_cpu_times("cpu  100 0 100 800 0 0 0 0\n").unwrap();
        // 200 jiffies later: 50 user, 50 system, 100 idle -> 50 % busy.
        let after = parse_cpu_times("cpu  150 0 150 900 0 0 0 0\n").unwrap();
        assert_eq!(cpu_percent(before, after), 50.0);
        assert_eq!(cpu_percent(after, after), 0.0, "no time passed");
        let all_idle = parse_cpu_times("cpu  150 0 150 1100 0 0 0 0\n").unwrap();
        assert_eq!(cpu_percent(after, all_idle), 0.0);
    }

    const MEMINFO: &str = "\
MemTotal:       16314452 kB
MemFree:         1203476 kB
MemAvailable:    9876544 kB
Buffers:          412344 kB
Cached:          6543210 kB
SwapCached:            0 kB
HugePages_Total:       0
";

    #[test]
    fn meminfo_gives_total_and_available_in_bytes() {
        assert_eq!(
            parse_meminfo(MEMINFO),
            Some((16_314_452 * 1024, 9_876_544 * 1024))
        );
    }

    #[test]
    fn meminfo_without_mem_available_uses_free_buffers_cached() {
        let old = "MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 150 kB\n";
        assert_eq!(parse_meminfo(old), Some((1000 * 1024, 300 * 1024)));
    }

    #[test]
    fn meminfo_edge_cases() {
        assert_eq!(parse_meminfo(""), None);
        assert_eq!(parse_meminfo("MemFree: 5 kB\n"), None, "no total");
        assert_eq!(parse_meminfo("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), None);
        // Available is never more than total.
        assert_eq!(
            parse_meminfo("MemTotal: 10 kB\nMemAvailable: 99 kB\n"),
            Some((10 * 1024, 10 * 1024))
        );
        // Unknown unit and garbage lines are skipped, not fatal.
        assert_eq!(
            parse_meminfo("junk\nMemTotal: 8 kB\nMemAvailable: 4 kB\nWeird: 3 MB\nX: y kB\n"),
            Some((8 * 1024, 4 * 1024))
        );
    }
}
