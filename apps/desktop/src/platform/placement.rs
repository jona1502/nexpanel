//! Choosing the monitor and work area for the NexSearch window and the tray popup on Linux (X11).
//! Pure: the monitor list, the pointer and the `_NET_WORKAREA` values are passed in, so the tests
//! need no X server. All numbers are physical pixels of the virtual screen.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
use crate::platform::Area;

/// A monitor: its rectangle and DPI scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub area: Area,
    pub scale: f64,
}

fn contains(area: Area, point: (i32, i32)) -> bool {
    point.0 >= area.left && point.0 < area.right && point.1 >= area.top && point.1 < area.bottom
}

/// Squared distance from `point` to the rectangle (0 inside).
fn distance_sq(area: Area, point: (i32, i32)) -> i64 {
    let dx = i64::from((area.left - point.0).max(point.0 - (area.right - 1)).max(0));
    let dy = i64::from((area.top - point.1).max(point.1 - (area.bottom - 1)).max(0));
    dx * dx + dy * dy
}

/// The monitor under `point`; a point outside every monitor (between two of different size)
/// takes the nearest one.
pub fn monitor_at(monitors: &[Monitor], point: (i32, i32)) -> Option<usize> {
    monitors
        .iter()
        .position(|m| contains(m.area, point))
        .or_else(|| {
            monitors
                .iter()
                .enumerate()
                .min_by_key(|(_, m)| distance_sq(m.area, point))
                .map(|(index, _)| index)
        })
}

/// The part of `monitor` the desktop leaves free (panels and docks excluded). `workarea` is the
/// work area of the whole desktop (`_NET_WORKAREA` has no per-monitor value); where it does not
/// overlap the monitor at all, or is unknown, the whole monitor counts.
pub fn work_area(monitor: Area, workarea: Option<Area>) -> Area {
    let Some(free) = workarea else {
        return monitor;
    };
    let clipped = Area {
        left: monitor.left.max(free.left),
        top: monitor.top.max(free.top),
        right: monitor.right.min(free.right),
        bottom: monitor.bottom.min(free.bottom),
    };
    if clipped.right > clipped.left && clipped.bottom > clipped.top {
        clipped
    } else {
        monitor
    }
}

/// Work area and scale for the window: the monitor under the pointer, or without a pointer
/// position the primary monitor (`primary` is its index), or the first one. `None` without
/// monitors.
pub fn target(
    monitors: &[Monitor],
    pointer: Option<(i32, i32)>,
    primary: Option<usize>,
    workarea: Option<Area>,
) -> Option<(Area, f64)> {
    let index = pointer
        .and_then(|point| monitor_at(monitors, point))
        .or(primary.filter(|index| *index < monitors.len()))
        .or(if monitors.is_empty() { None } else { Some(0) })?;
    let monitor = monitors[index];
    Some((work_area(monitor.area, workarea), monitor.scale))
}

/// The work area of `desktop` from the values of `_NET_WORKAREA` (x, y, width, height for each
/// desktop in turn). `None` if the property is too short or the rectangle is empty.
pub fn parse_workarea(values: &[u32], desktop: usize) -> Option<Area> {
    let rect = values.chunks_exact(4).nth(desktop)?;
    // The property is signed in principle; a huge value is garbage.
    let [x, y, width, height] = [rect[0], rect[1], rect[2], rect[3]].map(|v| i32::try_from(v).ok());
    let (x, y, width, height) = (x?, y?, width?, height?);
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(Area {
        left: x,
        top: y,
        right: x.checked_add(width)?,
        bottom: y.checked_add(height)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    fn mon(left: i32, top: i32, right: i32, bottom: i32, scale: f64) -> Monitor {
        Monitor {
            area: area(left, top, right, bottom),
            scale,
        }
    }

    /// Left 1920x1080 at 1x, right 2560x1440 at 2x, vertically offset.
    fn two() -> Vec<Monitor> {
        vec![mon(0, 0, 1920, 1080, 1.0), mon(1920, -200, 4480, 1240, 2.0)]
    }

    #[test]
    fn the_monitor_under_the_pointer_wins_edges_included() {
        let monitors = two();
        assert_eq!(monitor_at(&monitors, (0, 0)), Some(0));
        assert_eq!(monitor_at(&monitors, (1919, 1079)), Some(0));
        assert_eq!(
            monitor_at(&monitors, (1920, 500)),
            Some(1),
            "right edge belongs to the next"
        );
        assert_eq!(monitor_at(&monitors, (4479, -200)), Some(1));
        assert_eq!(monitor_at(&[], (0, 0)), None);
    }

    #[test]
    fn a_pointer_in_a_gap_takes_the_nearest_monitor() {
        let monitors = two();
        // Below the left monitor, which is shorter than the right one: nearer to the left.
        assert_eq!(monitor_at(&monitors, (100, 1200)), Some(0));
        // Far outside to the right.
        assert_eq!(monitor_at(&monitors, (9000, 0)), Some(1));
        assert_eq!(monitor_at(&monitors, (-50, -50)), Some(0));
    }

    #[test]
    fn work_area_is_the_monitor_minus_panels() {
        let monitor = area(0, 0, 1920, 1080);
        // A 28 px top panel.
        assert_eq!(
            work_area(monitor, Some(area(0, 28, 1920, 1080))),
            area(0, 28, 1920, 1080)
        );
        // The desktop's area spans two monitors; this one is clipped to it.
        assert_eq!(
            work_area(monitor, Some(area(0, 28, 4480, 1240))),
            area(0, 28, 1920, 1080)
        );
        assert_eq!(work_area(monitor, None), monitor);
    }

    #[test]
    fn a_work_area_that_misses_the_monitor_falls_back_to_the_monitor() {
        let monitor = area(1920, 0, 3840, 1080);
        assert_eq!(work_area(monitor, Some(area(0, 0, 1920, 1080))), monitor);
        assert_eq!(
            work_area(monitor, Some(area(2000, 100, 2000, 900))),
            monitor
        );
    }

    #[test]
    fn target_uses_pointer_then_primary_then_first() {
        let monitors = two();
        let right = (area(1920, -200, 4480, 1240), 2.0);
        let left = (area(0, 0, 1920, 1080), 1.0);
        assert_eq!(
            target(&monitors, Some((3000, 0)), Some(0), None),
            Some(right)
        );
        assert_eq!(target(&monitors, None, Some(1), None), Some(right));
        assert_eq!(target(&monitors, None, None, None), Some(left));
        assert_eq!(
            target(&monitors, None, Some(7), None),
            Some(left),
            "stale primary"
        );
        assert_eq!(target(&[], Some((0, 0)), None, None), None);
    }

    #[test]
    fn target_clips_to_the_desktop_work_area() {
        let monitors = two();
        let free = Some(area(0, 28, 4480, 1240));
        assert_eq!(
            target(&monitors, Some((10, 10)), None, free),
            Some((area(0, 28, 1920, 1080), 1.0))
        );
    }

    #[test]
    fn net_workarea_values_are_read_per_desktop() {
        let values = [0, 28, 1920, 1052, 0, 0, 1920, 1080];
        assert_eq!(parse_workarea(&values, 0), Some(area(0, 28, 1920, 1080)));
        assert_eq!(parse_workarea(&values, 1), Some(area(0, 0, 1920, 1080)));
        assert_eq!(parse_workarea(&values, 2), None, "no such desktop");
        assert_eq!(parse_workarea(&values[..3], 0), None, "truncated");
        assert_eq!(parse_workarea(&[0, 0, 0, 100], 0), None, "empty width");
        assert_eq!(parse_workarea(&[0, 0, 100, 0], 0), None, "empty height");
        assert_eq!(parse_workarea(&[0, 0, u32::MAX, 100], 0), None, "garbage");
        assert_eq!(
            parse_workarea(&[i32::MAX as u32, 0, 10, 10], 0),
            None,
            "overflow"
        );
        assert_eq!(parse_workarea(&[], 0), None);
    }
}
