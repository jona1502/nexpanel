//! Global hotkey for NexSearch (default Alt+Space).
//!
//! The registration logic is pure Rust behind [`HotkeyBackend`] so conflict handling can be
//! tested with a mock. The Win32 backend ([`SystemHotkey`]) owns a hidden message-only window on
//! the UI thread; `WM_HOTKEY` is delivered by the message pump that `slint::run_event_loop`
//! already runs, so no extra thread is needed.
//!
//! The Linux backend (`linux.rs`, X11 key grab via `x11rb`) waits for key presses on its own
//! thread and hands them to the UI thread; its pure parts are in `linux_keys.rs`.

/// Modifier keys of a [`Hotkey`], platform neutral. Each backend maps them to its own flags
/// (`MOD_*` for `RegisterHotKey`, X11 masks, portal strings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Modifiers = Modifiers(0);
    pub const ALT: Modifiers = Modifiers(1);
    pub const CTRL: Modifiers = Modifiers(1 << 1);
    pub const SHIFT: Modifiers = Modifiers(1 << 2);
    /// The Windows key (Super on Linux).
    pub const SUPER: Modifiers = Modifiers(1 << 3);

    /// True if every modifier of `other` is set.
    pub fn contains(self, other: Modifiers) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for Modifiers {
    type Output = Modifiers;
    fn bitor(self, rhs: Modifiers) -> Modifiers {
        Modifiers(self.0 | rhs.0)
    }
}

/// The non-modifier key of a [`Hotkey`], platform neutral.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Space,
    /// An upper case ASCII letter or a digit.
    Char(char),
    /// `F1` to `F24`.
    Function(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub key: Key,
}

impl Hotkey {
    pub const ALT_SPACE: Hotkey = Hotkey {
        modifiers: Modifiers::ALT,
        key: Key::Space,
    };

    /// Human readable name, e.g. `Alt+Leertaste`; the Super key is named as on this system
    /// ("Win" on Windows, "Super" on Linux).
    pub fn label(&self) -> String {
        self.label_with(crate::platform::UI.super_key)
    }

    /// `label` with an explicit name for the Super key.
    pub fn label_with(&self, super_key: &str) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (flag, name) in [
            (Modifiers::SUPER, super_key),
            (Modifiers::CTRL, "Strg"),
            (Modifiers::ALT, "Alt"),
            (Modifiers::SHIFT, "Umschalt"),
        ] {
            if self.modifiers.contains(flag) {
                parts.push(name.into());
            }
        }
        parts.push(match self.key {
            Key::Space => "Leertaste".into(),
            Key::Char(c) => c.to_string(),
            Key::Function(n) => format!("F{n}"),
        });
        parts.join("+")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyError {
    /// Another program (or the system) already owns the combination.
    Conflict,
    /// The system offers no way to register a hotkey (no X server on Linux, e.g. a Wayland
    /// session without XWayland).
    Unavailable,
    /// Any other backend error code (a Win32 error code on Windows).
    Other(u32),
}

/// Error number the platform reports for a taken combination; only Windows has one.
#[cfg(windows)]
const CONFLICT_CODE: &str = " (Fehler 1409)";
#[cfg(not(windows))]
const CONFLICT_CODE: &str = "";
/// Shown when no hotkey service is reachable (`HotkeyError::Unavailable`).
const UNAVAILABLE: &str = "kein X11-Server erreichbar (unter Wayland wird XWayland benötigt)";

impl std::fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict => write!(f, "Tastenkombination ist bereits belegt{CONFLICT_CODE}"),
            Self::Unavailable => write!(f, "{UNAVAILABLE}"),
            Self::Other(code) => write!(f, "Registrierung fehlgeschlagen (Fehler {code})"),
        }
    }
}

/// Registration service; the Win32 implementation and the test mock both implement it.
pub trait HotkeyBackend {
    fn register(&mut self, hotkey: Hotkey) -> Result<(), HotkeyError>;
    fn unregister(&mut self) -> Result<(), HotkeyError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyStatus {
    /// Not registered (yet, or released again).
    Inactive,
    Active,
    /// Combination already taken by someone else.
    Conflict,
    /// No hotkey service on this system (`HotkeyError::Unavailable`).
    Unavailable,
    Failed(u32),
}

impl HotkeyStatus {
    /// True if the user should be told that the hotkey does not work.
    pub fn is_problem(&self) -> bool {
        matches!(self, Self::Conflict | Self::Unavailable | Self::Failed(_))
    }

    /// Hint for the settings tab; empty while nothing is worth saying.
    pub fn message(&self, hotkey: &Hotkey) -> String {
        self.message_with(hotkey, None)
    }

    /// Like [`message`](Self::message); `fallback` is a previous hotkey that stayed active
    /// because `hotkey` could not be registered.
    pub fn message_with(&self, hotkey: &Hotkey, fallback: Option<&Hotkey>) -> String {
        let name = hotkey.label();
        let tail = match fallback {
            Some(old) => format!("Weiterhin aktiv: {}.", old.label()),
            None => "Die globale Suche ist per Tastenkombination nicht erreichbar.".into(),
        };
        match self {
            Self::Inactive => String::new(),
            Self::Active => format!("Globale Suche: {name}"),
            Self::Conflict => format!(
                "{name} ist bereits belegt ({}). {tail}",
                crate::platform::UI.hotkey_owner
            ),
            Self::Unavailable => format!("{name} ist nicht verfügbar: {UNAVAILABLE}. {tail}"),
            Self::Failed(code) => {
                format!("{name} konnte nicht registriert werden (Fehler {code}). {tail}")
            }
        }
    }
}

impl From<HotkeyError> for HotkeyStatus {
    fn from(error: HotkeyError) -> Self {
        match error {
            HotkeyError::Conflict => Self::Conflict,
            HotkeyError::Unavailable => Self::Unavailable,
            HotkeyError::Other(code) => Self::Failed(code),
        }
    }
}

/// Owns one registration: registers on demand, releases exactly once, never panics.
/// `hotkey`/`status` describe the requested combination; `active` is what is really registered
/// (differs while a previous hotkey stays alive after a failed change).
pub struct HotkeyManager<B: HotkeyBackend> {
    backend: B,
    hotkey: Hotkey,
    status: HotkeyStatus,
    active: Option<Hotkey>,
}

impl<B: HotkeyBackend> HotkeyManager<B> {
    pub fn new(backend: B, hotkey: Hotkey) -> Self {
        Self {
            backend,
            hotkey,
            status: HotkeyStatus::Inactive,
            active: None,
        }
    }

    pub fn hotkey(&self) -> Hotkey {
        self.hotkey
    }

    pub fn status(&self) -> HotkeyStatus {
        self.status
    }

    /// The previous hotkey that is still registered because the requested one failed.
    pub fn fallback(&self) -> Option<Hotkey> {
        self.active.filter(|active| *active != self.hotkey)
    }

    /// Settings hint for the current state.
    pub fn message(&self) -> String {
        self.status
            .message_with(&self.hotkey, self.fallback().as_ref())
    }

    /// Registers the hotkey. A no-op while already active; after a conflict it can be called
    /// again to retry.
    pub fn register(&mut self) -> HotkeyStatus {
        if self.status == HotkeyStatus::Active {
            return self.status;
        }
        self.release();
        self.try_register()
    }

    /// Switches to `hotkey` at runtime. If it cannot be registered the previous hotkey is
    /// registered again, so the search stays reachable ([`fallback`](Self::fallback)).
    /// Returns the status of the requested hotkey.
    pub fn set_hotkey(&mut self, hotkey: Hotkey) -> HotkeyStatus {
        if hotkey == self.hotkey && self.status == HotkeyStatus::Active {
            return self.status;
        }
        let previous = self.active;
        self.release();
        self.hotkey = hotkey;
        let status = self.try_register();
        if status.is_problem()
            && let Some(old) = previous.filter(|old| *old != hotkey)
        {
            match self.backend.register(old) {
                Ok(()) => {
                    self.active = Some(old);
                    log::info!("Hotkey {} bleibt aktiv", old.label());
                }
                Err(error) => log::warn!(
                    "Hotkey {} konnte nicht wiederhergestellt werden: {error}",
                    old.label()
                ),
            }
        }
        status
    }

    /// Gives up whatever is registered with the backend.
    fn release(&mut self) {
        if self.active.take().is_none() {
            return;
        }
        if let Err(error) = self.backend.unregister() {
            log::warn!(
                "Hotkey {} konnte nicht freigegeben werden: {error}",
                self.hotkey.label()
            );
        }
    }

    fn try_register(&mut self) -> HotkeyStatus {
        self.status = match self.backend.register(self.hotkey) {
            Ok(()) => {
                self.active = Some(self.hotkey);
                log::info!("Hotkey {} registriert", self.hotkey.label());
                HotkeyStatus::Active
            }
            Err(HotkeyError::Conflict) => {
                log::warn!(
                    "Hotkey {} ist bereits belegt{CONFLICT_CODE}, globale Suche nur ohne Hotkey",
                    self.hotkey.label()
                );
                HotkeyStatus::Conflict
            }
            Err(HotkeyError::Unavailable) => {
                log::warn!(
                    "Hotkey {} nicht registrierbar: {UNAVAILABLE}",
                    self.hotkey.label()
                );
                HotkeyStatus::Unavailable
            }
            Err(HotkeyError::Other(code)) => {
                log::error!(
                    "Hotkey {} nicht registrierbar (Fehler {code})",
                    self.hotkey.label()
                );
                HotkeyStatus::Failed(code)
            }
        };
        self.status
    }

    /// Releases the hotkey if (and only if) something is registered.
    pub fn unregister(&mut self) {
        self.release();
        self.status = HotkeyStatus::Inactive;
    }
}

impl<B: HotkeyBackend> Drop for HotkeyManager<B> {
    fn drop(&mut self) {
        self.unregister();
    }
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::SystemHotkey;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::SystemHotkey;
// Pure, so its tests also run on the Windows host.
#[cfg(any(target_os = "linux", test))]
mod linux_keys;
#[cfg(not(any(windows, target_os = "linux")))]
mod stub;
#[cfg(not(any(windows, target_os = "linux")))]
pub use stub::SystemHotkey;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};

    #[derive(Default)]
    struct Calls {
        registered: Vec<Hotkey>,
        unregistered: usize,
    }

    /// Replays scripted `register` results; `unregister` results are scripted separately.
    struct Mock {
        calls: Rc<RefCell<Calls>>,
        register_results: VecDeque<Result<(), HotkeyError>>,
        unregister_result: Result<(), HotkeyError>,
    }

    impl Mock {
        fn new(results: Vec<Result<(), HotkeyError>>) -> (Self, Rc<RefCell<Calls>>) {
            let calls = Rc::new(RefCell::new(Calls::default()));
            (
                Self {
                    calls: calls.clone(),
                    register_results: results.into(),
                    unregister_result: Ok(()),
                },
                calls,
            )
        }
    }

    impl HotkeyBackend for Mock {
        fn register(&mut self, hotkey: Hotkey) -> Result<(), HotkeyError> {
            self.calls.borrow_mut().registered.push(hotkey);
            self.register_results.pop_front().unwrap_or(Ok(()))
        }
        fn unregister(&mut self) -> Result<(), HotkeyError> {
            self.calls.borrow_mut().unregistered += 1;
            self.unregister_result
        }
    }

    #[test]
    fn successful_registration_is_active_and_released_on_drop() {
        let (mock, calls) = Mock::new(vec![Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        assert_eq!(manager.status(), HotkeyStatus::Inactive);
        assert_eq!(manager.register(), HotkeyStatus::Active);
        assert_eq!(calls.borrow().registered, vec![Hotkey::ALT_SPACE]);
        drop(manager);
        assert_eq!(calls.borrow().unregistered, 1);
    }

    #[test]
    fn conflict_is_reported_without_unregister() {
        let (mock, calls) = Mock::new(vec![Err(HotkeyError::Conflict)]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        assert_eq!(manager.register(), HotkeyStatus::Conflict);
        assert!(manager.status().is_problem());
        manager.unregister();
        drop(manager);
        assert_eq!(
            calls.borrow().unregistered,
            0,
            "nothing registered, nothing to release"
        );
    }

    #[test]
    fn other_error_keeps_code() {
        let (mock, _) = Mock::new(vec![Err(HotkeyError::Other(1400))]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        assert_eq!(manager.register(), HotkeyStatus::Failed(1400));
        assert!(manager.status().is_problem());
    }

    #[test]
    fn register_is_idempotent_while_active() {
        let (mock, calls) = Mock::new(vec![Ok(()), Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        manager.register();
        assert_eq!(calls.borrow().registered.len(), 1);
    }

    #[test]
    fn retry_after_conflict_can_succeed() {
        let (mock, calls) = Mock::new(vec![Err(HotkeyError::Conflict), Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        assert_eq!(manager.register(), HotkeyStatus::Conflict);
        assert_eq!(manager.register(), HotkeyStatus::Active);
        assert_eq!(calls.borrow().registered.len(), 2);
        assert!(!manager.status().is_problem());
    }

    #[test]
    fn unregister_releases_once() {
        let (mock, calls) = Mock::new(vec![Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        manager.unregister();
        manager.unregister();
        assert_eq!(manager.status(), HotkeyStatus::Inactive);
        drop(manager);
        assert_eq!(calls.borrow().unregistered, 1);
    }

    #[test]
    fn failing_unregister_does_not_panic_and_resets_status() {
        let (mut mock, calls) = Mock::new(vec![Ok(())]);
        mock.unregister_result = Err(HotkeyError::Other(1419));
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        manager.unregister();
        assert_eq!(manager.status(), HotkeyStatus::Inactive);
        assert_eq!(calls.borrow().unregistered, 1);
    }

    #[test]
    fn modifiers_combine_and_report_membership() {
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        assert!(both.contains(Modifiers::CTRL));
        assert!(both.contains(Modifiers::SHIFT));
        assert!(both.contains(Modifiers::CTRL | Modifiers::SHIFT));
        assert!(!both.contains(Modifiers::ALT));
        assert!(!both.contains(Modifiers::CTRL | Modifiers::ALT));
        assert!(Modifiers::NONE.contains(Modifiers::NONE));
        assert!(!Modifiers::NONE.contains(Modifiers::ALT));
    }

    #[test]
    fn labels_and_messages() {
        assert_eq!(Hotkey::ALT_SPACE.label(), "Alt+Leertaste");
        assert_eq!(
            Hotkey {
                modifiers: Modifiers::CTRL | Modifiers::SHIFT,
                key: Key::Char('K')
            }
            .label(),
            "Strg+Umschalt+K"
        );
        assert_eq!(
            Hotkey {
                modifiers: Modifiers::SUPER,
                key: Key::Function(1)
            }
            .label_with("Win"),
            "Win+F1"
        );
        assert_eq!(
            Hotkey {
                modifiers: Modifiers::SUPER | Modifiers::ALT,
                key: Key::Space
            }
            .label(),
            format!("{}+Alt+Leertaste", crate::platform::UI.super_key)
        );
        let hk = Hotkey::ALT_SPACE;
        assert_eq!(HotkeyStatus::Inactive.message(&hk), "");
        assert_eq!(
            HotkeyStatus::Active.message(&hk),
            "Globale Suche: Alt+Leertaste"
        );
        assert!(HotkeyStatus::Conflict.message(&hk).contains("belegt"));
        assert!(HotkeyStatus::Failed(5).message(&hk).contains("Fehler 5"));
        assert!(!HotkeyStatus::Active.is_problem());
        assert!(!HotkeyStatus::Inactive.is_problem());
    }

    const CTRL_ALT_SPACE: Hotkey = Hotkey {
        modifiers: Modifiers(Modifiers::CTRL.0 | Modifiers::ALT.0),
        key: Key::Space,
    };

    #[test]
    fn changing_hotkey_releases_old_and_registers_new() {
        let (mock, calls) = Mock::new(vec![Ok(()), Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        assert_eq!(manager.set_hotkey(CTRL_ALT_SPACE), HotkeyStatus::Active);
        assert_eq!(manager.hotkey(), CTRL_ALT_SPACE);
        assert_eq!(manager.fallback(), None);
        assert_eq!(
            calls.borrow().registered,
            vec![Hotkey::ALT_SPACE, CTRL_ALT_SPACE]
        );
        assert_eq!(calls.borrow().unregistered, 1);
        assert_eq!(manager.message(), "Globale Suche: Strg+Alt+Leertaste");
        drop(manager);
        assert_eq!(calls.borrow().unregistered, 2);
    }

    #[test]
    fn conflicting_change_keeps_previous_hotkey_alive() {
        let (mock, calls) = Mock::new(vec![Ok(()), Err(HotkeyError::Conflict), Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        assert_eq!(manager.set_hotkey(CTRL_ALT_SPACE), HotkeyStatus::Conflict);
        assert!(manager.status().is_problem());
        assert_eq!(manager.fallback(), Some(Hotkey::ALT_SPACE));
        assert_eq!(
            calls.borrow().registered,
            vec![Hotkey::ALT_SPACE, CTRL_ALT_SPACE, Hotkey::ALT_SPACE]
        );
        let message = manager.message();
        assert!(
            message.contains("Strg+Alt+Leertaste ist bereits belegt"),
            "{message}"
        );
        assert!(
            message.contains("Weiterhin aktiv: Alt+Leertaste"),
            "{message}"
        );
        drop(manager);
        assert_eq!(calls.borrow().unregistered, 2, "old one released on drop");
    }

    #[test]
    fn failed_change_without_restorable_previous_has_no_fallback() {
        let (mock, _) = Mock::new(vec![
            Ok(()),
            Err(HotkeyError::Conflict),
            Err(HotkeyError::Other(5)),
        ]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        assert_eq!(manager.set_hotkey(CTRL_ALT_SPACE), HotkeyStatus::Conflict);
        assert_eq!(manager.fallback(), None);
        assert!(manager.message().contains("nicht erreichbar"));
    }

    #[test]
    fn changing_after_initial_conflict_registers_the_new_one() {
        let (mock, calls) = Mock::new(vec![Err(HotkeyError::Conflict), Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        assert_eq!(manager.register(), HotkeyStatus::Conflict);
        assert_eq!(manager.set_hotkey(CTRL_ALT_SPACE), HotkeyStatus::Active);
        assert_eq!(manager.fallback(), None);
        assert_eq!(
            calls.borrow().unregistered,
            0,
            "nothing was registered before"
        );
    }

    #[test]
    fn setting_the_same_hotkey_is_a_noop_when_active_and_a_retry_after_conflict() {
        let (mock, calls) = Mock::new(vec![Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        manager.set_hotkey(Hotkey::ALT_SPACE);
        assert_eq!(calls.borrow().registered.len(), 1);

        let (mock, calls) = Mock::new(vec![Err(HotkeyError::Conflict), Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        assert_eq!(manager.set_hotkey(Hotkey::ALT_SPACE), HotkeyStatus::Active);
        assert_eq!(calls.borrow().registered.len(), 2);
    }

    #[test]
    fn register_after_fallback_drops_it_and_retries_the_requested_hotkey() {
        let (mock, calls) = Mock::new(vec![Ok(()), Err(HotkeyError::Conflict), Ok(()), Ok(())]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        manager.register();
        manager.set_hotkey(CTRL_ALT_SPACE);
        assert_eq!(manager.register(), HotkeyStatus::Active);
        assert_eq!(manager.fallback(), None);
        assert_eq!(calls.borrow().unregistered, 2);
        assert_eq!(calls.borrow().registered.last(), Some(&CTRL_ALT_SPACE));
    }

    #[test]
    fn unavailable_backend_is_a_problem_with_its_own_message() {
        let (mock, calls) = Mock::new(vec![Err(HotkeyError::Unavailable)]);
        let mut manager = HotkeyManager::new(mock, Hotkey::ALT_SPACE);
        assert_eq!(manager.register(), HotkeyStatus::Unavailable);
        assert!(manager.status().is_problem());
        assert_eq!(
            HotkeyStatus::from(HotkeyError::Unavailable),
            HotkeyStatus::Unavailable
        );
        let message = manager.message();
        assert!(message.contains("X11"), "{message}");
        assert!(message.contains("nicht erreichbar"), "{message}");
        manager.unregister();
        drop(manager);
        assert_eq!(calls.borrow().unregistered, 0, "nothing was registered");
    }

    #[test]
    fn error_display_mentions_code() {
        #[cfg(windows)]
        assert!(HotkeyError::Conflict.to_string().contains("1409"));
        assert!(HotkeyError::Unavailable.to_string().contains("X11"));
        assert!(HotkeyError::Other(7).to_string().contains('7'));
    }
}
