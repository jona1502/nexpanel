//! Linux side of the NexSearch window: starting an app from its `.desktop` file, the clipboard
//! and the placement. The decisions are pure and tested in `nexsearch::desktop_source` and
//! `placement`; this module only does the system calls.
use super::{
    placement::{self, Monitor},
    window_bounds,
};
use crate::{
    config::SearchPosition,
    nexsearch::{desktop_entry, desktop_source},
    platform::Area,
};
use std::{cell::RefCell, os::unix::process::CommandExt, path::Path, process::Stdio};
use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, Window},
    rust_connection::RustConnection,
};

/// Starts the application of the `.desktop` file `path`: the `Exec` line without a shell
/// (see `desktop_entry`), detached into its own process group so closing NexPanel or a Ctrl+C in
/// the terminal that started it does not reach the app, with the standard streams closed. The
/// exit of the app is only logged; a failing start is the returned error.
pub fn launch(path: &Path) -> Result<(), String> {
    let locales = desktop_entry::locales_from_env(|name| std::env::var(name).ok());
    let mut plan = desktop_source::plan_from_file(path, &locales)?;
    // A `Path=` that does not exist would fail the start; the app may not need it.
    plan.working_dir = plan.working_dir.filter(|dir| Path::new(dir).is_dir());
    let program = plan.argv[0].clone();
    let mut command = desktop_source::command(&plan);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("{program}: {error}"))?;
    // Collects the exit status so the child does not stay a zombie for as long as NexPanel runs.
    let reaper = std::thread::Builder::new()
        .name("nexpanel-launch".into())
        .stack_size(64 * 1024)
        .spawn(move || match child.wait() {
            Ok(status) if !status.success() => {
                log::warn!("{program} beendet mit {status}");
            }
            Ok(_) => {}
            Err(error) => log::warn!("{program}: Warten fehlgeschlagen: {error}"),
        });
    if let Err(error) = reaper {
        // The app runs; only its exit status is never collected.
        log::warn!("Launch-Thread nicht startbar: {error}");
    }
    Ok(())
}

thread_local! {
    /// One connection for the whole session: on X11 the clipboard content is served by this
    /// process, so it must stay alive after `copy_text` returns (arboard keeps a server thread
    /// behind it and hands the text to a clipboard manager when it is dropped).
    static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
}

/// Puts `text` on the clipboard. Call it on the UI thread.
pub fn copy_text(text: &str) -> Result<(), String> {
    CLIPBOARD.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new().map_err(|error| error.to_string())?);
        }
        let clipboard = slot.as_mut().ok_or("Zwischenablage nicht verfügbar")?;
        clipboard
            .set_text(text.to_owned())
            .map_err(|error| error.to_string())
    })
}

/// What the X server says about the pointer and the free part of the desktop.
struct XQuery {
    pointer: Option<(i32, i32)>,
    workarea: Option<Area>,
}

/// One X connection for the placement, kept for the session (the window is placed several
/// times per opening) and dropped when a request fails so the next call reconnects.
struct XInfo {
    conn: RustConnection,
    root: Window,
    workarea: Atom,
    current_desktop: Atom,
}

impl XInfo {
    fn connect() -> Option<Self> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atom = |name: &[u8]| -> Option<Atom> {
            Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom)
        };
        let workarea = atom(b"_NET_WORKAREA")?;
        let current_desktop = atom(b"_NET_CURRENT_DESKTOP")?;
        Some(Self {
            conn,
            root,
            workarea,
            current_desktop,
        })
    }

    fn cardinals(&self, property: Atom) -> Result<Vec<u32>, ReplyError> {
        let reply = self
            .conn
            .get_property(false, self.root, property, AtomEnum::CARDINAL, 0, 1024)?
            .reply()?;
        Ok(reply.value32().map(Iterator::collect).unwrap_or_default())
    }

    fn query(&self) -> Result<XQuery, ReplyError> {
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        let desktop = self
            .cardinals(self.current_desktop)?
            .first()
            .map_or(0, |index| *index as usize);
        let workarea = placement::parse_workarea(&self.cardinals(self.workarea)?, desktop);
        Ok(XQuery {
            pointer: Some((i32::from(pointer.root_x), i32::from(pointer.root_y))),
            workarea,
        })
    }
}

thread_local! {
    static X: RefCell<Option<XInfo>> = const { RefCell::new(None) };
}

/// Pointer position and work area; both `None` without an X server (the placement then falls
/// back to the primary monitor).
fn query_x() -> XQuery {
    X.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = XInfo::connect();
        }
        let Some(info) = slot.as_ref() else {
            return XQuery {
                pointer: None,
                workarea: None,
            };
        };
        match info.query() {
            Ok(query) => query,
            Err(error) => {
                log::debug!("X11-Abfrage fehlgeschlagen: {error}");
                *slot = None;
                XQuery {
                    pointer: None,
                    workarea: None,
                }
            }
        }
    })
}

/// Centres `window` (physical pixels, the scale of the monitor under the pointer) like
/// [`window_bounds`] says. Without a pointer position the primary monitor is used. Cheap and
/// idempotent: call it before and after the first show. A Wayland compositor ignores positions
/// (the window runs through XWayland, where they work).
pub fn place_on_cursor_monitor(
    window: &slint::Window,
    logical_height: f32,
    position: SearchPosition,
) {
    use slint::winit_030::WinitWindowAccessor;
    let Some((monitors, primary)) = window.with_winit_window(|native| {
        let handles: Vec<_> = native.available_monitors().collect();
        let primary = native
            .primary_monitor()
            .and_then(|primary| handles.iter().position(|handle| *handle == primary));
        let monitors: Vec<Monitor> = handles
            .iter()
            .map(|handle| {
                let origin = handle.position();
                let size = handle.size();
                Monitor {
                    area: Area {
                        left: origin.x,
                        top: origin.y,
                        right: origin.x.saturating_add_unsigned(size.width),
                        bottom: origin.y.saturating_add_unsigned(size.height),
                    },
                    scale: handle.scale_factor(),
                }
            })
            .collect();
        (monitors, primary)
    }) else {
        return;
    };
    let x = query_x();
    let Some((work, scale)) = placement::target(&monitors, x.pointer, primary, x.workarea) else {
        return;
    };
    let bounds = window_bounds(work, scale, position);
    let height = (f64::from(logical_height) * scale).round().max(1.0) as u32;
    let size = slint::PhysicalSize::new(bounds.physical_width, height);
    if window.size() != size {
        window.set_size(size);
    }
    window.with_winit_window(|native| {
        let desired = slint::winit_030::winit::dpi::PhysicalPosition::new(
            bounds.position.0,
            bounds.position.1,
        );
        if native.outer_position().ok() != Some(desired) {
            native.set_outer_position(desired);
        }
    });
}
