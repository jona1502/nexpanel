//! Decides what the NexSearch hotkey registration has to do when the switch or the hotkey
//! setting changes, and executes it against a [`HotkeyManager`].
//!
//! Tray balloons: only a problem at program start or after a hotkey change while the switch is
//! on may show one. Turning the switch on never does (the settings hint is enough), and neither
//! does a missing hotkey window, anything while the switch is off, or the hotkey going back to
//! the saved value after a failed save.
use crate::{
    config::SearchHotkey,
    hotkey::{HotkeyBackend, HotkeyManager, HotkeyStatus},
};

/// What is currently applied to the system.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Applied {
    /// Nothing decided yet (program start).
    #[default]
    Unset,
    /// Switched off, nothing registered.
    Off,
    /// Switched on with this hotkey (registered, or tried and reported).
    On(SearchHotkey),
}

/// The wanted state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    pub enabled: bool,
    pub hotkey: SearchHotkey,
    /// The user caused this (a click). A state reported back by the settings worker is not:
    /// it may only revert a failed save, which must stay silent.
    pub user_action: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Release,
    Register { balloon: bool },
}

/// Pure decision: what to do and what is applied afterwards. The hotkey only counts while on.
/// Only a changed choice (or the first one) registers: saving unrelated settings must neither
/// retry a conflicting hotkey nor show its balloon again. A balloon is allowed for the first
/// choice (program start) and for a hotkey change the user made.
pub fn decide(applied: Applied, want: Want) -> (Action, Applied) {
    if !want.enabled {
        return match applied {
            Applied::Off => (Action::Nothing, Applied::Off),
            _ => (Action::Release, Applied::Off),
        };
    }
    let next = Applied::On(want.hotkey);
    match applied {
        Applied::On(current) if current == want.hotkey => (Action::Nothing, next),
        Applied::Off => (Action::Register { balloon: false }, next),
        Applied::Unset => (Action::Register { balloon: true }, next),
        Applied::On(_) => (
            Action::Register {
                balloon: want.user_action,
            },
            next,
        ),
    }
}

/// Result of a [`HotkeyControl::sync`] that changed something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncEffect {
    /// Text for the settings hint; empty while nothing is worth saying.
    pub status: String,
    pub warning: bool,
    /// Tray balloon text, only for a problem where a balloon is allowed.
    pub balloon: Option<String>,
    /// The hotkey was released (switch off): the caller closes an open search window.
    pub released: bool,
}

#[derive(Debug, Default)]
pub struct HotkeyControl {
    applied: Applied,
}

impl HotkeyControl {
    /// Brings the registration in line with `want`. `None` means nothing changed.
    /// Without a manager (`window_error` set, or capture mode) nothing is registered; while on,
    /// `window_error` is reported as the hint, never as a balloon.
    pub fn sync<B: HotkeyBackend>(
        &mut self,
        manager: Option<&mut HotkeyManager<B>>,
        window_error: Option<HotkeyStatus>,
        want: Want,
    ) -> Option<SyncEffect> {
        let was_on = matches!(self.applied, Applied::On(_));
        let (action, next) = decide(self.applied, want);
        self.applied = next;
        match action {
            Action::Nothing => None,
            Action::Release => {
                if let Some(manager) = manager {
                    manager.unregister();
                }
                Some(SyncEffect {
                    status: String::new(),
                    warning: false,
                    balloon: None,
                    // Only a hotkey that was on can have a search window to close.
                    released: was_on,
                })
            }
            Action::Register { balloon } => {
                if let Some(manager) = manager {
                    let status = manager.set_hotkey(want.hotkey.hotkey());
                    let message = manager.message();
                    let problem = status.is_problem();
                    Some(SyncEffect {
                        balloon: (balloon && problem).then(|| message.clone()),
                        status: message,
                        warning: problem,
                        released: false,
                    })
                } else {
                    window_error.map(|status| SyncEffect {
                        status: status.message(&want.hotkey.hotkey()),
                        warning: true,
                        balloon: None,
                        released: false,
                    })
                }
            }
        }
    }

    /// True only while the switch is on; the hotkey handler ignores presses otherwise.
    pub fn accepts_hotkey(&self) -> bool {
        matches!(self.applied, Applied::On(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::{Hotkey, HotkeyBackend, HotkeyError};
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};
    const A: SearchHotkey = SearchHotkey::AltSpace;
    const C: SearchHotkey = SearchHotkey::CtrlAltSpace;
    const W: SearchHotkey = SearchHotkey::WinAltSpace;
    const TAKEN: Result<(), HotkeyError> = Err(HotkeyError::Conflict);
    #[derive(Default)]
    struct Log {
        registered: Vec<Hotkey>,
        unregistered: usize,
    }
    struct Mock {
        log: Rc<RefCell<Log>>,
        results: VecDeque<Result<(), HotkeyError>>,
    }
    impl HotkeyBackend for Mock {
        fn register(&mut self, h: Hotkey) -> Result<(), HotkeyError> {
            self.log.borrow_mut().registered.push(h);
            self.results.pop_front().unwrap_or(Ok(()))
        }
        fn unregister(&mut self) -> Result<(), HotkeyError> {
            self.log.borrow_mut().unregistered += 1;
            Ok(())
        }
    }
    fn rig(
        r: Vec<Result<(), HotkeyError>>,
    ) -> (HotkeyControl, HotkeyManager<Mock>, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        let m = HotkeyManager::new(
            Mock {
                log: log.clone(),
                results: r.into(),
            },
            Hotkey::ALT_SPACE,
        );
        (HotkeyControl::default(), m, log)
    }
    fn want(enabled: bool, hotkey: SearchHotkey) -> Want {
        Want {
            enabled,
            hotkey,
            user_action: true,
        }
    }
    /// A state reported back by the settings worker, not caused by a click.
    fn snap(enabled: bool, hotkey: SearchHotkey) -> Want {
        Want {
            user_action: false,
            ..want(enabled, hotkey)
        }
    }

    #[test]
    fn decide_table() {
        use {Action::*, Applied::*};
        let cases = [
            (Unset, want(true, A), Register { balloon: true }, On(A)),
            (Unset, want(false, A), Release, Off),
            (Off, want(true, A), Register { balloon: false }, On(A)),
            (Off, want(false, C), Nothing, Off),
            (On(A), want(true, A), Nothing, On(A)),
            (On(A), want(true, C), Register { balloon: true }, On(C)),
            (On(A), want(false, A), Release, Off),
            (Unset, snap(true, A), Register { balloon: true }, On(A)),
            (On(C), snap(true, A), Register { balloon: false }, On(A)),
        ];
        for (applied, w, action, next) in cases {
            assert_eq!(decide(applied, w), (action, next), "{applied:?} {w:?}");
        }
    }
    #[test]
    fn enabled_start_registers_once_and_balloons_on_conflict() {
        let (mut ctl, mut m, log) = rig(vec![TAKEN]);
        let e = ctl.sync(Some(&mut m), None, want(true, A)).unwrap();
        assert!(e.warning && !e.released);
        assert_eq!(e.balloon.as_deref(), Some(e.status.as_str()));
        assert_eq!(log.borrow().registered, vec![Hotkey::ALT_SPACE]);
    }
    #[test]
    fn snapshot_reverting_the_hotkey_stays_silent_but_start_conflict_balloons() {
        let (mut ctl, mut m, _) = rig(vec![Ok(()), Ok(()), TAKEN]);
        ctl.sync(Some(&mut m), None, want(true, A));
        ctl.sync(Some(&mut m), None, want(true, C));
        let e = ctl.sync(Some(&mut m), None, snap(true, A)).unwrap();
        assert!(e.warning && e.balloon.is_none(), "save failed: hint only");
        let (mut ctl, mut m, _) = rig(vec![TAKEN]);
        let e = ctl.sync(Some(&mut m), None, snap(true, A)).unwrap();
        assert!(e.balloon.is_some(), "first snapshot is the start");
        let (mut ctl, mut m, _) = rig(vec![Ok(()), TAKEN]);
        ctl.sync(Some(&mut m), None, snap(true, A));
        let e = ctl.sync(Some(&mut m), None, want(true, C)).unwrap();
        assert!(e.balloon.is_some(), "user changed the hotkey");
    }
    #[test]
    fn disabled_start_never_registers() {
        let (mut ctl, mut m, log) = rig(vec![]);
        let e = ctl.sync(Some(&mut m), None, want(false, A)).unwrap();
        assert_eq!((e.status.as_str(), e.warning, e.balloon), ("", false, None));
        assert!(!e.released, "nothing was shown, nothing to close");
        assert!(log.borrow().registered.is_empty() && !ctl.accepts_hotkey());
    }
    #[test]
    fn off_then_on_with_same_hotkey_registers_again_without_balloon() {
        let (mut ctl, mut m, log) = rig(vec![]);
        ctl.sync(Some(&mut m), None, want(true, A));
        assert!(
            ctl.sync(Some(&mut m), None, want(false, A))
                .unwrap()
                .released
        );
        assert!(!ctl.accepts_hotkey());
        let e = ctl.sync(Some(&mut m), None, want(true, A)).unwrap();
        assert!(!e.warning && e.balloon.is_none() && ctl.accepts_hotkey());
        assert_eq!(log.borrow().registered, vec![Hotkey::ALT_SPACE; 2]);
        assert_eq!(log.borrow().unregistered, 1);
    }
    #[test]
    fn repeating_the_same_state_does_nothing() {
        let (mut ctl, mut m, log) = rig(vec![]);
        assert!(ctl.sync(Some(&mut m), None, want(true, A)).is_some());
        assert!(ctl.sync(Some(&mut m), None, want(true, A)).is_none());
        ctl.sync(Some(&mut m), None, want(false, A));
        assert!(ctl.sync(Some(&mut m), None, want(false, A)).is_none());
        assert_eq!(
            (log.borrow().registered.len(), log.borrow().unregistered),
            (1, 1)
        );
    }
    #[test]
    fn hotkey_change_while_off_registers_at_turn_on_without_balloon() {
        let (mut ctl, mut m, log) = rig(vec![Ok(()), TAKEN]);
        ctl.sync(Some(&mut m), None, want(true, A));
        ctl.sync(Some(&mut m), None, want(false, A));
        assert!(ctl.sync(Some(&mut m), None, want(false, C)).is_none());
        assert_eq!(
            log.borrow().registered.len(),
            1,
            "nothing registered while off"
        );
        let e = ctl.sync(Some(&mut m), None, want(true, C)).unwrap();
        assert!(
            e.warning && e.balloon.is_none(),
            "conflict at turn-on: settings hint only"
        );
        assert_eq!(log.borrow().registered, vec![Hotkey::ALT_SPACE, C.hotkey()]);
    }
    #[test]
    fn conflict_then_off_then_on_retries_once_silently() {
        let (mut ctl, mut m, log) = rig(vec![TAKEN, TAKEN]);
        assert!(
            ctl.sync(Some(&mut m), None, want(true, A))
                .unwrap()
                .balloon
                .is_some()
        );
        ctl.sync(Some(&mut m), None, want(false, A));
        assert_eq!(log.borrow().unregistered, 0, "nothing was registered");
        let e = ctl.sync(Some(&mut m), None, want(true, A)).unwrap();
        assert!(e.warning && e.balloon.is_none());
        assert_eq!(log.borrow().registered.len(), 2);
    }
    #[test]
    fn off_releases_the_fallback_hotkey_and_leaves_none_behind() {
        let (mut ctl, mut m, log) = rig(vec![Ok(()), TAKEN, Ok(())]);
        ctl.sync(Some(&mut m), None, want(true, A));
        let e = ctl.sync(Some(&mut m), None, want(true, C)).unwrap();
        assert!(
            e.balloon
                .as_deref()
                .unwrap()
                .contains("Weiterhin aktiv: Alt+Leertaste")
        );
        assert_eq!(m.fallback(), Some(Hotkey::ALT_SPACE));
        ctl.sync(Some(&mut m), None, want(false, C));
        assert_eq!(
            (log.borrow().unregistered, m.fallback(), m.status()),
            (2, None, HotkeyStatus::Inactive)
        );
        let e = ctl.sync(Some(&mut m), None, want(true, C)).unwrap();
        assert!(!e.warning && e.balloon.is_none());
        assert_eq!(log.borrow().registered.last(), Some(&C.hotkey()));
        assert_eq!(m.fallback(), None);
    }
    #[test]
    fn balloon_on_change_only_for_a_problem() {
        let (mut ctl, mut m, _) = rig(vec![Ok(()), Ok(()), TAKEN]);
        ctl.sync(Some(&mut m), None, want(true, A));
        assert!(
            ctl.sync(Some(&mut m), None, want(true, C))
                .unwrap()
                .balloon
                .is_none()
        );
        assert!(
            ctl.sync(Some(&mut m), None, want(true, W))
                .unwrap()
                .balloon
                .is_some()
        );
    }
    #[test]
    fn no_x_server_is_a_hint_while_on_and_never_a_balloon() {
        // `SystemHotkey::new` of the X11 backend fails without a display (Wayland, no XWayland).
        let down = Some(HotkeyStatus::from(HotkeyError::Unavailable));
        let mut ctl = HotkeyControl::default();
        let e = ctl.sync::<Mock>(None, down, want(true, A)).unwrap();
        assert!(e.warning && e.balloon.is_none());
        assert!(
            e.status.contains("X11") && e.status.contains("XWayland"),
            "{}",
            e.status
        );
        let e = ctl.sync::<Mock>(None, down, want(false, A)).unwrap();
        assert!(!e.warning && e.status.is_empty(), "off: no warning");
    }
    #[test]
    fn lost_x_connection_at_register_time_is_reported_like_a_conflict() {
        let (mut ctl, mut m, log) = rig(vec![Err(HotkeyError::Unavailable), Ok(())]);
        let e = ctl.sync(Some(&mut m), None, want(true, A)).unwrap();
        assert!(e.warning && e.balloon.is_some());
        assert_eq!(m.status(), HotkeyStatus::Unavailable);
        // Switching off and on retries once the server is back; the release finds nothing.
        ctl.sync(Some(&mut m), None, want(false, A));
        assert_eq!(log.borrow().unregistered, 0);
        let e = ctl.sync(Some(&mut m), None, want(true, A)).unwrap();
        assert!(!e.warning && e.balloon.is_none() && ctl.accepts_hotkey());
        assert_eq!(m.status(), HotkeyStatus::Active);
    }
    #[test]
    fn missing_hotkey_window_warns_only_while_enabled() {
        let down = Some(HotkeyStatus::Failed(5));
        let mut ctl = HotkeyControl::default();
        let e = ctl.sync::<Mock>(None, down, want(false, A)).unwrap();
        assert!(!e.warning && e.status.is_empty(), "off: no warning");
        let e = ctl.sync::<Mock>(None, down, want(true, A)).unwrap();
        assert!(e.warning && e.status.contains("Fehler 5") && e.balloon.is_none());
        ctl.sync::<Mock>(None, down, want(false, A));
        let e = ctl.sync::<Mock>(None, down, want(true, A)).unwrap();
        assert!(e.warning, "warning is shown again after turning on");
    }
}
