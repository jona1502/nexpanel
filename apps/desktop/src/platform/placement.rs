//! Choosing the monitor and work area for the NexSearch window and the tray popup on Linux (X11).
//! Pure: the monitor list, the pointer and the `_NET_WORKAREA` values are passed in, so the tests
//! need no X server. All numbers are physical pixels of the virtual screen.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
use crate::platform::Area;
use std::time::Duration;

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

/// The monitor a window goes to with its free part and scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub monitor: Area,
    pub work: Area,
    pub scale: f64,
}

/// The monitor under the pointer, or without a pointer position the primary monitor (`primary`
/// is its index), or the first one. `None` without monitors.
pub fn select(
    monitors: &[Monitor],
    pointer: Option<(i32, i32)>,
    primary: Option<usize>,
    workarea: Option<Area>,
) -> Option<Selection> {
    let index = pointer
        .and_then(|point| monitor_at(monitors, point))
        .or(primary.filter(|index| *index < monitors.len()))
        .or(if monitors.is_empty() { None } else { Some(0) })?;
    let monitor = monitors[index];
    Some(Selection {
        monitor: monitor.area,
        work: work_area(monitor.area, workarea),
        scale: monitor.scale,
    })
}

/// Work area and scale for the window, see [`select`].
pub fn target(
    monitors: &[Monitor],
    pointer: Option<(i32, i32)>,
    primary: Option<usize>,
    workarea: Option<Area>,
) -> Option<(Area, f64)> {
    select(monitors, pointer, primary, workarea).map(|s| (s.work, s.scale))
}

/// How long the position of a tray click stays usable for placing the popup.
pub const CLICK_TTL: Duration = Duration::from_secs(2);

/// The position a tray click reported (`Activate(x, y)`), if it is usable: a host that does not
/// know the position sends (0, 0), and an old click belongs to an earlier opening.
pub fn usable_click(click: (i32, i32), age: Duration) -> Option<(i32, i32)> {
    (click != (0, 0) && age <= CLICK_TTL).then_some(click)
}

/// Where the popup attaches. While the popup is already shown the point stays (the placement
/// runs several times per opening and the pointer moves meanwhile); otherwise a tray click
/// beats the pointer. `trust_pointer` is false in a Wayland session: XWayland only sees the
/// pointer over X11 windows, so over the panel it reports a stale position. `None` means
/// unknown: the popup goes to the corner of the work area.
pub fn anchor_point(
    visible: bool,
    kept: Option<(i32, i32)>,
    click: Option<(i32, i32)>,
    pointer: Option<(i32, i32)>,
    trust_pointer: bool,
) -> Option<(i32, i32)> {
    if visible && kept.is_some() {
        return kept;
    }
    click.or(pointer.filter(|_| trust_pointer))
}

/// Anchor for a popup without a known tray position: the corner of the work area next to the
/// panel. The panel is where the work area is smaller than the monitor; with panels on both
/// edges (or none) the bottom right counts, the usual place of a tray.
pub fn corner_point(monitor: Area, work: Area) -> (i32, i32) {
    let top = work.top.saturating_sub(monitor.top);
    let bottom = monitor.bottom.saturating_sub(work.bottom);
    if top > bottom {
        (work.right, work.top)
    } else {
        (work.right, work.bottom)
    }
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
    fn select_keeps_the_monitor_beside_the_work_area() {
        let monitors = two();
        let s = select(
            &monitors,
            Some((3000, 0)),
            None,
            Some(area(0, 28, 4480, 1240)),
        )
        .unwrap();
        assert_eq!(s.monitor, area(1920, -200, 4480, 1240));
        assert_eq!(s.work, area(1920, 28, 4480, 1240));
        assert_eq!(s.scale, 2.0);
    }

    #[test]
    fn a_click_needs_a_position_and_to_be_fresh() {
        assert_eq!(usable_click((10, 20), Duration::ZERO), Some((10, 20)));
        assert_eq!(usable_click((10, 20), CLICK_TTL), Some((10, 20)));
        assert_eq!(
            usable_click((-1900, 1060), Duration::from_secs(1)),
            Some((-1900, 1060))
        );
        assert_eq!(
            usable_click((10, 20), CLICK_TTL + Duration::from_millis(1)),
            None
        );
        assert_eq!(
            usable_click((0, 0), Duration::ZERO),
            None,
            "unknown position"
        );
    }

    #[test]
    fn the_anchor_prefers_the_click_and_holds_while_shown() {
        let (kept, click, pointer) = (Some((1, 1)), Some((2, 2)), Some((3, 3)));
        assert_eq!(anchor_point(false, kept, click, pointer, true), click);
        assert_eq!(anchor_point(false, kept, None, pointer, true), pointer);
        assert_eq!(anchor_point(true, kept, click, pointer, true), kept);
        assert_eq!(
            anchor_point(true, None, click, pointer, true),
            click,
            "first call while already shown"
        );
        assert_eq!(anchor_point(false, kept, None, None, true), None);
    }

    #[test]
    fn a_wayland_session_does_not_trust_the_pointer_but_the_click() {
        assert_eq!(anchor_point(false, None, None, Some((3, 3)), false), None);
        assert_eq!(
            anchor_point(false, None, Some((2, 2)), Some((3, 3)), false),
            Some((2, 2))
        );
    }

    #[test]
    fn the_corner_is_next_to_the_panel() {
        let monitor = area(0, 0, 1920, 1080);
        // GNOME: top bar.
        assert_eq!(corner_point(monitor, area(0, 32, 1920, 1080)), (1920, 32));
        // KDE or a dock at the bottom.
        assert_eq!(corner_point(monitor, area(0, 0, 1920, 1032)), (1920, 1032));
        // No panel, or a panel on the side only: bottom right.
        assert_eq!(corner_point(monitor, monitor), (1920, 1080));
        assert_eq!(corner_point(monitor, area(48, 0, 1920, 1080)), (1920, 1080));
        // Second monitor, top panel.
        let right = area(1920, 0, 3840, 1080);
        assert_eq!(corner_point(right, area(1920, 28, 3840, 1080)), (3840, 28));
    }

    #[test]
    fn the_corner_anchor_places_the_popup_inside_the_work_area() {
        use crate::platform::{Anchor, popup_bounds_at};
        let monitor = area(0, 0, 1920, 1080);
        let work = area(0, 32, 1920, 1080);
        let (x, y) = corner_point(monitor, work);
        let bounds = popup_bounds_at(work, Anchor::Point((x, y)), 1.0);
        assert_eq!(
            bounds.position,
            (1920 - 8 - 392, 32 + 8),
            "top right under the bar"
        );
        let work = area(0, 0, 1920, 1032);
        let (x, y) = corner_point(monitor, work);
        let bounds = popup_bounds_at(work, Anchor::Point((x, y)), 1.0);
        assert_eq!(
            bounds.position,
            (1920 - 8 - 392, 1032 - 8 - 440),
            "bottom right above the panel"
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
