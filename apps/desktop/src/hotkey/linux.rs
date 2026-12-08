//! X11 backend: a passive key grab on the root window (`XGrabKey`), through the pure Rust
//! `x11rb` client, so no system library is linked. It also serves an X11 session's XWayland
//! (the app forces X11, see `platform::force_x11`); there the grab only sees keys while an X11
//! window has the focus, a limit of Wayland compositors.
//!
//! One connection is shared by the UI thread (grab and release, which need the replies to learn
//! about `BadAccess`) and an event thread that does nothing but wait for key presses. A press
//! is handed to the UI thread with `slint::invoke_from_event_loop`, where the handler runs; the
//! handler itself never leaves that thread. Without an X server (a Wayland session without
//! XWayland) `new` returns `HotkeyError::Unavailable`; nothing panics.
//!
//! The pure decisions (keysyms, lock-key variants, event matching, auto-repeat) are in
//! `linux_keys` and tested there.
use super::{
    Hotkey, HotkeyBackend, HotkeyError,
    linux_keys::{self, Grab, Masks, RepeatFilter},
};
use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};
use x11rb::{
    connection::Connection,
    errors::{ConnectionError, ReplyError, ReplyOrIdError},
    protocol::{
        ErrorKind, Event,
        xkb::{self, ConnectionExt as _},
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode,
            ModMask, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
};

/// How long `Drop` waits for the event thread before it lets go of it.
const STOP_WAIT: Duration = Duration::from_secs(2);

thread_local! {
    /// The handler of the UI thread that created the backend; the event thread cannot hold it
    /// (it is not `Send`) and asks the UI thread to run it.
    static HANDLER: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Runs the handler. Always on the UI thread.
fn run_handler() {
    // Cloned out first: a handler that touches the hotkey again must not meet a borrowed cell.
    let handler = HANDLER.with(|slot| slot.borrow().clone());
    if let Some(handler) = handler
        && catch_unwind(AssertUnwindSafe(|| handler())).is_err()
    {
        log::error!("Panik im Hotkey-Handler abgefangen");
    }
}

/// `BadAccess` means another client already grabbed the combination (the desktop's own
/// shortcuts count): that is the conflict.
fn classify(error: &ReplyError) -> HotkeyError {
    match error {
        ReplyError::X11Error(error) if matches!(error.error_kind, ErrorKind::Access) => {
            HotkeyError::Conflict
        }
        ReplyError::X11Error(error) => HotkeyError::Other(u32::from(error.error_code)),
        ReplyError::ConnectionError(_) => HotkeyError::Unavailable,
    }
}

fn connection_lost(error: ConnectionError) -> HotkeyError {
    log::warn!("X11-Verbindung gestört: {error}");
    HotkeyError::Unavailable
}

fn reply_failed(error: ReplyError) -> HotkeyError {
    classify(&error)
}

struct Shared {
    conn: RustConnection,
    root: Window,
    /// Never mapped; only receives the message that stops the event thread.
    helper: Window,
    /// What the event thread looks for; `None` while nothing is grabbed.
    grab: Mutex<Option<Grab>>,
    /// Counts grabs and releases; the event thread forgets its key state when it changes.
    generation: AtomicU32,
}

/// The grab that is in place, to be released again.
struct Active {
    keycode: u8,
    variants: Vec<u16>,
}

pub struct SystemHotkey {
    shared: Arc<Shared>,
    active: Option<Active>,
    thread: Option<JoinHandle<()>>,
    /// Signalled (or closed) when the event thread has ended.
    stopped: mpsc::Receiver<()>,
}

impl SystemHotkey {
    /// Must be called on the UI thread; `handler` runs there. `Unavailable` if there is no X
    /// server to talk to.
    pub fn new(handler: Box<dyn Fn()>) -> Result<Self, HotkeyError> {
        let (conn, screen) = x11rb::connect(None).map_err(|error| {
            log::warn!("Kein X11-Server erreichbar: {error}");
            HotkeyError::Unavailable
        })?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .map(|screen| screen.root)
            .ok_or(HotkeyError::Unavailable)?;
        let helper = create_helper(&conn, root).map_err(|error| {
            log::warn!("X11-Hilfsfenster nicht erstellbar: {error}");
            HotkeyError::Unavailable
        })?;
        enable_detectable_repeat(&conn);
        let shared = Arc::new(Shared {
            conn,
            root,
            helper,
            grab: Mutex::new(None),
            generation: AtomicU32::new(0),
        });
        let (done, stopped) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("nexpanel-hotkey".into())
            .spawn({
                let shared = shared.clone();
                move || {
                    event_loop(&shared);
                    let _ = done.send(());
                }
            })
            .map_err(|error| {
                log::error!("Hotkey-Thread nicht startbar: {error}");
                HotkeyError::Other(linux_keys::ERROR_REQUEST)
            })?;
        HANDLER.with(|slot| *slot.borrow_mut() = Some(Rc::from(handler)));
        Ok(Self {
            shared,
            active: None,
            thread: Some(thread),
            stopped,
        })
    }

    /// Takes the grab back (all variants). Failing requests only matter as a lost connection.
    fn release_grab(&mut self) -> Result<(), HotkeyError> {
        let Some(active) = self.active.take() else {
            return Ok(());
        };
        let shared = &self.shared;
        *shared.grab.lock().unwrap_or_else(|e| e.into_inner()) = None;
        shared.generation.fetch_add(1, Ordering::Relaxed);
        let mut result = Ok(());
        for variant in active.variants {
            if let Err(error) =
                shared
                    .conn
                    .ungrab_key(active.keycode, shared.root, ModMask::from(variant))
            {
                result = Err(connection_lost(error));
            }
        }
        shared.conn.flush().map_err(connection_lost)?;
        result
    }
}

impl HotkeyBackend for SystemHotkey {
    fn register(&mut self, hotkey: Hotkey) -> Result<(), HotkeyError> {
        // The manager releases first; a stray earlier grab must not stay behind anyway.
        let _ = self.release_grab();
        let shared = self.shared.clone();
        let conn = &shared.conn;
        let keysym =
            linux_keys::keysym(hotkey.key).ok_or(HotkeyError::Other(linux_keys::ERROR_NO_KEY))?;

        // Read the layout fresh each time: the user may have switched it since the last grab.
        let setup = conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let count = max.saturating_sub(min).saturating_add(1);
        let keyboard = conn
            .get_keyboard_mapping(min, count)
            .map_err(connection_lost)?
            .reply()
            .map_err(reply_failed)?;
        let per_keycode = usize::from(keyboard.keysyms_per_keycode);
        let keycode = linux_keys::keycode_for(keysym, min, per_keycode, &keyboard.keysyms)
            .ok_or(HotkeyError::Other(linux_keys::ERROR_NO_KEY))?;
        let modifiers = conn
            .get_modifier_mapping()
            .map_err(connection_lost)?
            .reply()
            .map_err(reply_failed)?;
        let masks = Masks::from_mappings(
            min,
            per_keycode,
            &keyboard.keysyms,
            modifiers.keycodes.len() / 8,
            &modifiers.keycodes,
        );
        let base = masks.base(hotkey.modifiers);
        let variants = masks.grab_variants(base);

        // All lock-key variants or none: a failure undoes the ones that already succeeded.
        let mut granted = Vec::with_capacity(variants.len());
        let mut failure = None;
        for variant in variants {
            let sent = conn.grab_key(
                false,
                shared.root,
                ModMask::from(variant),
                keycode,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            );
            match sent.map_err(connection_lost).and_then(|cookie| {
                // `check` waits for the server's verdict: this is where `BadAccess` shows up.
                cookie.check().map_err(reply_failed)
            }) {
                Ok(()) => granted.push(variant),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        if let Some(error) = failure {
            for variant in granted {
                let _ = conn.ungrab_key(keycode, shared.root, ModMask::from(variant));
            }
            let _ = conn.flush();
            return Err(error);
        }

        *shared.grab.lock().unwrap_or_else(|e| e.into_inner()) = Some(Grab {
            keycode,
            base,
            masks,
        });
        shared.generation.fetch_add(1, Ordering::Relaxed);
        self.active = Some(Active {
            keycode,
            variants: granted,
        });
        Ok(())
    }

    fn unregister(&mut self) -> Result<(), HotkeyError> {
        self.release_grab()
    }
}

impl Drop for SystemHotkey {
    fn drop(&mut self) {
        let _ = self.release_grab();
        // Wakes the event thread: a message with an empty event mask goes to the client that
        // created the window, which is this connection.
        let shared = &self.shared;
        let wake = ClientMessageEvent::new(32, shared.helper, AtomEnum::CARDINAL, [0u32; 5]);
        let sent = shared
            .conn
            .send_event(false, shared.helper, EventMask::NO_EVENT, wake)
            .is_ok()
            && shared.conn.flush().is_ok();
        if let Some(thread) = self.thread.take() {
            // A thread that cannot be woken is let go instead of blocking the shutdown; the
            // connection closes with the process and the server drops its windows and grabs.
            if sent
                && !matches!(
                    self.stopped.recv_timeout(STOP_WAIT),
                    Err(mpsc::RecvTimeoutError::Timeout)
                )
            {
                let _ = thread.join();
            } else {
                log::warn!("Hotkey-Thread beendet sich nicht, wird freigegeben");
            }
        }
        HANDLER.with(|slot| *slot.borrow_mut() = None);
    }
}

fn create_helper(conn: &RustConnection, root: Window) -> Result<Window, ReplyOrIdError> {
    let id = conn.generate_id()?;
    conn.create_window(
        0,
        id,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new(),
    )?
    .check()?;
    Ok(id)
}

/// Asks the server not to send a release before every auto-repeat press (XKB, optional).
/// Without it `RepeatFilter` falls back to its time gap.
fn enable_detectable_repeat(conn: &RustConnection) {
    let result = (|| -> Result<(), ReplyError> {
        conn.xkb_use_extension(1, 0)?.reply()?;
        let flag = xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT;
        conn.xkb_per_client_flags(
            xkb::ID::USE_CORE_KBD.into(),
            flag,
            flag,
            0u32.into(),
            0u32.into(),
            0u32.into(),
        )?
        .reply()?;
        Ok(())
    })();
    if let Err(error) = result {
        log::debug!("XKB: Auto-Repeat nicht erkennbar ({error}), Zeitfilter bleibt");
    }
}

/// Waits for key events until the helper window gets the stop message or the connection ends.
fn event_loop(shared: &Shared) {
    let mut filter = RepeatFilter::default();
    let mut generation = shared.generation.load(Ordering::Relaxed);
    loop {
        let event = match shared.conn.wait_for_event() {
            Ok(event) => event,
            Err(error) => {
                log::warn!("X11-Verbindung beendet: {error}");
                break;
            }
        };
        let now = shared.generation.load(Ordering::Relaxed);
        if now != generation {
            // A new grab starts with a clean key state (a release may have gone unseen).
            generation = now;
            filter = RepeatFilter::default();
        }
        match event {
            Event::KeyPress(press) => {
                let grab = *shared.grab.lock().unwrap_or_else(|e| e.into_inner());
                let ours = grab.is_some_and(|grab| grab.matches(press.detail, press.state.into()));
                if ours && filter.press(press.time) {
                    // Fails once the UI event loop has ended (shutdown): nothing to do then.
                    let _ = slint::invoke_from_event_loop(run_handler);
                }
            }
            Event::KeyRelease(_) => filter.release(),
            Event::ClientMessage(message) if message.window == shared.helper => break,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use x11rb::x11_utils::X11Error;

    fn error(kind: ErrorKind, code: u8) -> ReplyError {
        ReplyError::X11Error(X11Error {
            error_kind: kind,
            error_code: code,
            sequence: 1,
            bad_value: 0,
            minor_opcode: 0,
            major_opcode: 33,
            extension_name: None,
            request_name: Some("GrabKey"),
        })
    }

    #[test]
    fn bad_access_is_the_conflict() {
        assert_eq!(
            classify(&error(ErrorKind::Access, 10)),
            HotkeyError::Conflict
        );
    }

    #[test]
    fn other_x11_errors_keep_their_code() {
        assert_eq!(classify(&error(ErrorKind::Value, 2)), HotkeyError::Other(2));
        assert_eq!(
            classify(&error(ErrorKind::Window, 3)),
            HotkeyError::Other(3)
        );
    }

    #[test]
    fn a_broken_connection_is_unavailable() {
        let lost = ReplyError::ConnectionError(ConnectionError::UnknownError);
        assert_eq!(classify(&lost), HotkeyError::Unavailable);
    }
}
