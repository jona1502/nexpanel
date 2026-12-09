//! What the X server (or XWayland) says about the pointer and the free part of the desktop, plus
//! the monitor list of the window. Shared by the NexSearch window and the tray popup; the
//! decisions on top of it are pure and tested in `placement`.
use super::{
    Area,
    placement::{self, Monitor},
};
use std::cell::RefCell;
use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, Window},
    rust_connection::RustConnection,
};

/// Pointer position and work area of the desktop; each is `None` if unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XQuery {
    pub pointer: Option<(i32, i32)>,
    pub workarea: Option<Area>,
}

/// One X connection for the placement, kept for the session (a window is placed several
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
/// back to the primary monitor). Call it on the UI thread: the connection is per thread.
pub fn query() -> XQuery {
    X.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = XInfo::connect();
        }
        let Some(info) = slot.as_ref() else {
            return XQuery::default();
        };
        match info.query() {
            Ok(query) => query,
            Err(error) => {
                log::debug!("X11-Abfrage fehlgeschlagen: {error}");
                *slot = None;
                XQuery::default()
            }
        }
    })
}

/// Monitors of the window's display (physical pixels, with their scale) and the index of the
/// primary one. `None` while the native window does not exist yet.
pub fn monitors(window: &slint::Window) -> Option<(Vec<Monitor>, Option<usize>)> {
    use slint::winit_030::WinitWindowAccessor;
    window.with_winit_window(|native| {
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
    })
}
