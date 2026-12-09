//! The hand-over between the threads of the Linux tray and the UI thread. The StatusNotifierItem
//! service, the notification listener and the logind listener run on their own threads; the
//! handler of `TrayHost::new` is not `Send` and belongs to the UI thread, so events travel
//! through `slint::invoke_from_event_loop` and meet the handler there. Nothing in here talks to
//! D-Bus, so the tests run on every host.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
use super::{TrayEvent, guarded};
use std::{cell::RefCell, rc::Rc, sync::mpsc, time::Duration};

/// Handler of the tray events (UI thread).
pub type Handler = Rc<dyn Fn(TrayEvent)>;
/// Reads the autostart switch (UI thread).
pub type AutostartState = Rc<dyn Fn() -> bool>;

thread_local! {
    /// The handler of the UI thread that created the host.
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    /// Current state of the autostart switch, for the check mark of the menu.
    static AUTOSTART: RefCell<Option<AutostartState>> = const { RefCell::new(None) };
}

/// How long the menu waits for the UI thread to tell the autostart state.
const AUTOSTART_WAIT: Duration = Duration::from_millis(250);

/// Registers the callbacks. UI thread only.
pub fn install(handler: Handler, autostart: AutostartState) {
    HANDLER.with(|slot| *slot.borrow_mut() = Some(handler));
    AUTOSTART.with(|slot| *slot.borrow_mut() = Some(autostart));
}

/// Forgets the callbacks: events still on their way are dropped. UI thread only.
pub fn clear() {
    HANDLER.with(|slot| slot.borrow_mut().take());
    AUTOSTART.with(|slot| slot.borrow_mut().take());
}

/// Runs the handler for `event`; a panic in it is logged, not propagated. UI thread only.
pub fn deliver(event: TrayEvent) {
    // Cloned out first: a handler that ends up in `install`/`clear` must not meet a borrowed cell.
    let handler = HANDLER.with(|slot| slot.borrow().clone());
    if let Some(handler) = handler {
        guarded(|| handler(event));
    }
}

/// The autostart state, asked on the UI thread.
pub fn autostart_now() -> Option<bool> {
    let query = AUTOSTART.with(|slot| slot.borrow().clone())?;
    let mut state = None;
    guarded(|| state = Some(query()));
    state
}

/// What logind's `PrepareForSleep(preparing)` means for the app: going to sleep needs nothing,
/// waking up (`preparing == false`) makes the timers check themselves at once.
pub fn sleep_event(preparing: bool) -> Option<TrayEvent> {
    (!preparing).then_some(TrayEvent::Resumed)
}

/// Sends `event` to the UI thread. Callable from any thread; dropped silently when the event
/// loop is not running (startup, shutdown).
pub fn emit(event: TrayEvent) {
    let _ = slint::invoke_from_event_loop(move || deliver(event));
}

/// The autostart state, asked from another thread: `None` if the UI thread does not answer in
/// time or the event loop is gone (the caller keeps what it knew).
pub fn query_autostart() -> Option<bool> {
    let (tx, rx) = mpsc::channel();
    slint::invoke_from_event_loop(move || {
        let _ = tx.send(autostart_now());
    })
    .ok()?;
    rx.recv_timeout(AUTOSTART_WAIT).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    type Seen = Rc<RefCell<Vec<TrayEvent>>>;

    fn recorder() -> (Handler, Seen) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        (Rc::new(move |event| sink.borrow_mut().push(event)), seen)
    }

    #[test]
    fn delivered_events_reach_the_installed_handler_in_order() {
        let (handler, seen) = recorder();
        install(handler, Rc::new(|| false));
        deliver(TrayEvent::Toggle);
        deliver(TrayEvent::Quit);
        assert_eq!(*seen.borrow(), [TrayEvent::Toggle, TrayEvent::Quit]);
        clear();
    }

    #[test]
    fn events_after_clear_or_before_install_are_dropped() {
        deliver(TrayEvent::Open);
        let (handler, seen) = recorder();
        install(handler, Rc::new(|| true));
        clear();
        deliver(TrayEvent::Open);
        assert!(seen.borrow().is_empty());
        assert_eq!(autostart_now(), None);
    }

    #[test]
    fn only_waking_up_is_an_event() {
        assert_eq!(sleep_event(true), None);
        assert_eq!(sleep_event(false), Some(TrayEvent::Resumed));
    }

    #[test]
    fn a_panicking_handler_does_not_unwind_into_the_caller() {
        install(Rc::new(|_| panic!("kaputt")), Rc::new(|| false));
        deliver(TrayEvent::Toggle);
        clear();
    }

    #[test]
    fn the_autostart_state_comes_from_the_installed_callback() {
        let on = Rc::new(Cell::new(false));
        let source = on.clone();
        install(Rc::new(|_| {}), Rc::new(move || source.get()));
        assert_eq!(autostart_now(), Some(false));
        on.set(true);
        assert_eq!(autostart_now(), Some(true));
        install(Rc::new(|_| {}), Rc::new(|| panic!("kaputt")));
        assert_eq!(autostart_now(), None, "a panic is no answer");
        clear();
    }
}
