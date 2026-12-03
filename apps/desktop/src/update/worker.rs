//! Background thread that runs the update state machine. The UI thread only sends commands
//! and reads snapshots; every network and file operation happens here.

use super::{
    engine::{self, SetupPackage, Stage, Transport},
    install,
    machine::{Effect, ErrorKind, Event, Machine, State, UpdateError},
    release::Release,
    setup,
    version::Version,
};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Manual or scheduled check; ignored while busy.
    Check,
    /// The user clicked "Jetzt aktualisieren".
    Install,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub state: State,
    /// This exe was installed by the setup and can be updated.
    pub can_install: bool,
    /// The setup of the new version is running; the UI quits the app now so the setup can
    /// replace the files. The setup starts NexPanel again afterwards.
    pub quit: bool,
}

/// Flat values for the settings tab (`update-*` properties in `main.slint`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub state: i32,
    pub version: String,
    /// 0..=100 while the size is known, otherwise -1.
    pub progress: i32,
    pub error_kind: i32,
    pub error_detail: String,
    /// The installation can be replaced by the updater.
    pub managed: bool,
    pub busy: bool,
    /// Show "Jetzt aktualisieren".
    pub can_install: bool,
}

impl Snapshot {
    pub fn view(&self) -> View {
        let state = &self.state;
        let error = state.error();
        // After "installed but not restarted" another install would only repeat itself.
        let retryable = error.is_none_or(|e| e.kind != ErrorKind::RestartFailed);
        View {
            state: state.code(),
            version: state
                .release()
                .map(|r| r.version.to_string())
                .unwrap_or_default(),
            progress: state.percent().map_or(-1, i32::from),
            error_kind: error.map_or(0, |e| e.kind.code()),
            error_detail: error.map(|e| e.detail.clone()).unwrap_or_default(),
            managed: self.can_install,
            busy: state.is_busy(),
            can_install: self.can_install
                && !state.is_busy()
                && state.installable().is_some()
                && retryable,
        }
    }
}

/// Everything that touches the system. The real one works on the install and temp
/// directories, tests use a mock.
pub trait Installer {
    /// Whether this installation can be updated (installed by the setup, marker matching).
    fn detect(&self) -> Result<(), UpdateError>;
    /// Removes leftovers of earlier updates.
    fn cleanup(&self);
    /// Writes the verified setup to a temp folder and starts it silently. It waits for this
    /// process to exit, installs and starts NexPanel again.
    fn launch(&self, setup: &SetupPackage) -> Result<(), UpdateError>;
}

/// Installer for the running exe.
pub struct FsInstaller {
    exe: Option<PathBuf>,
    temp: PathBuf,
}

impl FsInstaller {
    pub fn new(exe: Option<PathBuf>) -> Self {
        Self {
            exe,
            temp: std::env::temp_dir(),
        }
    }

    fn target(&self) -> Result<install::Target, UpdateError> {
        let exe = self.exe.as_deref().ok_or_else(|| {
            UpdateError::new(ErrorKind::NotInstalled, "Pfad der Anwendung unbekannt")
        })?;
        Ok(install::detect_setup_target(exe)?)
    }
}

fn launch_error(context: &str, error: &io::Error) -> UpdateError {
    let kind = if error.kind() == io::ErrorKind::PermissionDenied {
        ErrorKind::NoWritePermission
    } else {
        ErrorKind::InstallFailed
    };
    UpdateError::new(kind, format!("{context}: {error}"))
}

impl Installer for FsInstaller {
    fn detect(&self) -> Result<(), UpdateError> {
        self.target().map(|_| ())
    }

    fn cleanup(&self) {
        // `.old` files of updates made by earlier versions, which replaced files in place.
        if let Some(exe) = self.exe.as_deref()
            && let Ok(target) = install::detect_target(exe)
        {
            let removed = install::cleanup_old(&target.dir);
            if removed > 0 {
                log::info!("Update: {removed} Reste einer früheren Aktualisierung entfernt");
            }
        }
        let removed = setup::cleanup(&self.temp, std::time::SystemTime::now());
        if removed > 0 {
            log::info!("Update: {removed} alte Setup-Dateien entfernt");
        }
    }

    fn launch(&self, package: &SetupPackage) -> Result<(), UpdateError> {
        self.target()?;
        let staged = setup::stage(&self.temp, &package.name, &package.data)
            .map_err(|e| launch_error("Setup konnte nicht gespeichert werden", &e))?;
        log::info!(
            "Update: starte {} (Protokoll: {})",
            staged.exe.display(),
            staged.log.display()
        );
        setup::launch(&staged).map_err(|e| launch_error("Setup konnte nicht gestartet werden", &e))
    }
}

pub struct Handle {
    pub tx: Sender<Command>,
    pub rx: Receiver<Snapshot>,
    /// Set on application exit so a running download stops early.
    pub cancel: Arc<AtomicBool>,
}

type TransportResult = Result<Box<dyn Transport>, UpdateError>;

/// Starts the worker. `make_transport` runs on the worker thread (WinHTTP handles stay there).
pub fn spawn(
    current: Version,
    include_prerelease: bool,
    make_transport: impl FnOnce() -> TransportResult + Send + 'static,
    installer: impl Installer + Send + 'static,
    crashed: &crate::logging::CrashFlag,
) -> Handle {
    let (tx, commands) = mpsc::channel();
    let (out, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    crate::logging::spawn_worker("nexpanel-update", crashed, move || {
        run(
            &commands,
            &out,
            &worker_cancel,
            &current,
            include_prerelease,
            make_transport,
            &installer,
        );
    });
    Handle { tx, rx, cancel }
}

/// Download progress is sent at most this often (plus on every whole-percent change).
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

fn run(
    commands: &Receiver<Command>,
    out: &Sender<Snapshot>,
    cancel: &AtomicBool,
    current: &Version,
    include_prerelease: bool,
    make_transport: impl FnOnce() -> TransportResult,
    installer: &dyn Installer,
) {
    installer.cleanup();
    let can_install = match installer.detect() {
        Ok(()) => true,
        Err(e) => {
            log::info!("Update: Installation nicht ersetzbar ({e}); nur Prüfen möglich");
            false
        }
    };
    let transport = make_transport();
    let mut machine = Machine::default();
    let send = |machine: &Machine, quit: bool| {
        let _ = out.send(Snapshot {
            state: machine.state().clone(),
            can_install,
            quit,
        });
    };
    send(&machine, false);
    while let Ok(command) = commands.recv() {
        match command {
            Command::Shutdown => break,
            Command::Check => {
                if machine.handle(Event::CheckRequested) != Effect::StartCheck {
                    continue;
                }
                send(&machine, false);
                let result = match &transport {
                    Ok(t) => engine::check(t.as_ref(), current, include_prerelease),
                    Err(e) => Err(e.clone()),
                };
                match &result {
                    Ok(Some(r)) => log::info!("Update: Version {} verfügbar", r.version),
                    Ok(None) => log::info!("Update: aktuell ({current})"),
                    Err(e) => log::warn!("Update: Prüfung fehlgeschlagen: {e}"),
                }
                machine.handle(Event::CheckFinished(result));
                send(&machine, false);
            }
            Command::Install => {
                if let Effect::StartDownload(release) = machine.handle(Event::InstallRequested) {
                    send(&machine, false);
                    let quit = install_flow(
                        &mut machine,
                        &release,
                        &transport,
                        installer,
                        current,
                        cancel,
                        &send,
                    );
                    send(&machine, quit);
                }
            }
        }
    }
}

fn fail(machine: &mut Machine, error: UpdateError) {
    log::error!("Update fehlgeschlagen ({:?}): {error}", error.kind);
    machine.handle(Event::Failed(error));
}

/// Download, verify, start the setup. Returns `true` once the setup runs and the app must exit.
fn install_flow(
    machine: &mut Machine,
    release: &Release,
    transport: &TransportResult,
    installer: &dyn Installer,
    current: &Version,
    cancel: &AtomicBool,
    send: &dyn Fn(&Machine, bool),
) -> bool {
    log::info!("Update: Installation von {} gestartet", release.version);
    // Before downloading anything: an installation that cannot be replaced fails early.
    if let Err(e) = installer.detect() {
        fail(machine, e);
        return false;
    }
    let transport = match transport {
        Ok(t) => t.as_ref(),
        Err(e) => {
            fail(machine, e.clone());
            return false;
        }
    };
    let mut last_sent = (Instant::now(), 255u8);
    let package = engine::download_setup(transport, current, release, &mut |stage| {
        match stage {
            Stage::Downloading { done, total } => {
                machine.handle(Event::Progress { done, total });
                let percent = machine.state().percent().unwrap_or(0);
                if percent != last_sent.1 || last_sent.0.elapsed() >= PROGRESS_INTERVAL {
                    last_sent = (Instant::now(), percent);
                    send(machine, false);
                }
            }
            Stage::Verifying => {
                machine.handle(Event::Downloaded);
                send(machine, false);
            }
        }
        !cancel.load(Ordering::Relaxed)
    });
    let package = match package {
        Ok(p) => p,
        Err(e) => {
            fail(machine, e);
            return false;
        }
    };
    machine.handle(Event::Verified);
    send(machine, false);
    machine.handle(Event::InstallStarted);
    send(machine, false);
    if let Err(e) = installer.launch(&package) {
        fail(machine, e);
        return false;
    }
    log::info!(
        "Update: Setup für Version {} gestartet, NexPanel beendet sich",
        package.version
    );
    machine.handle(Event::Installed) == Effect::Exit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{
        engine::tests::MockTransport,
        release::{RELEASES_API_URL, package_name, setup_name, test_release},
        sha256,
    };
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockInstaller {
        managed: bool,
        fail_launch: bool,
        calls: Mutex<Vec<&'static str>>,
        launched: Mutex<Vec<SetupPackage>>,
    }

    impl Installer for &MockInstaller {
        fn detect(&self) -> Result<(), UpdateError> {
            self.calls.lock().unwrap().push("detect");
            if self.managed {
                Ok(())
            } else {
                Err(UpdateError::new(ErrorKind::NotInstalled, "dev build"))
            }
        }
        fn cleanup(&self) {
            self.calls.lock().unwrap().push("cleanup");
        }
        fn launch(&self, setup: &SetupPackage) -> Result<(), UpdateError> {
            self.calls.lock().unwrap().push("launch");
            if self.fail_launch {
                Err(UpdateError::new(ErrorKind::InstallFailed, "spawn"))
            } else {
                self.launched.lock().unwrap().push(setup.clone());
                Ok(())
            }
        }
    }

    fn installs(m: &MockInstaller) -> usize {
        m.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| **c == "launch")
            .count()
    }

    fn setup_exe() -> Vec<u8> {
        let mut exe = b"MZ".to_vec();
        exe.resize(4096, 1);
        exe
    }

    fn api_body(tag: &str) -> Vec<u8> {
        let name = package_name(&tag[1..]);
        let setup = setup_name(&tag[1..]);
        format!(
            r#"[{{"tag_name":"{tag}","draft":false,"prerelease":true,"assets":[{{"name":"{name}","size":10}},{{"name":"{name}.sha256","size":10}},{{"name":"{setup}","size":10}},{{"name":"{setup}.sha256","size":10}}]}}]"#
        )
        .into_bytes()
    }

    /// Transport that serves a release `tag` with its setup.
    fn transport(tag: &str, tamper: bool) -> MockTransport {
        let release = test_release(tag);
        let setup = setup_exe();
        let hash = format!("{}  {}", sha256::hex_digest(&setup), release.setup.name);
        let served = if tamper {
            let mut s = setup.clone();
            let mid = s.len() / 2;
            s[mid] ^= 1;
            s
        } else {
            setup
        };
        MockTransport::default()
            .with(RELEASES_API_URL, Ok(api_body(tag)))
            .with(&release.setup_sha256.url, Ok(hash.into_bytes()))
            .with(&release.setup.url, Ok(served))
    }

    /// Runs the worker over `commands` and returns the snapshots it produced.
    fn drive(commands: &[Command], t: MockTransport, installer: &MockInstaller) -> Vec<Snapshot> {
        let (tx, rx) = mpsc::channel();
        let (out, snapshots) = mpsc::channel();
        for c in commands {
            tx.send(*c).unwrap();
        }
        tx.send(Command::Shutdown).unwrap();
        let cancel = AtomicBool::new(false);
        run(
            &rx,
            &out,
            &cancel,
            &Version::parse("0.1.0").unwrap(),
            true,
            move || Ok(Box::new(t) as Box<dyn Transport>),
            &installer,
        );
        drop(out);
        snapshots.iter().collect()
    }

    fn codes(snapshots: &[Snapshot]) -> Vec<i32> {
        snapshots.iter().map(|s| s.state.code()).collect()
    }

    #[test]
    fn check_alone_never_downloads_or_installs() {
        let installer = MockInstaller {
            managed: true,
            ..Default::default()
        };
        let t = transport("v0.2.0", false);
        let snaps = drive(&[Command::Check], t, &installer);
        // Idle, Checking, Available
        assert_eq!(codes(&snaps), [0, 1, 3]);
        assert!(snaps.iter().all(|s| !s.quit));
        assert_eq!(installs(&installer), 0);
        assert!(!installer.calls.lock().unwrap().contains(&"restart"));
    }

    #[test]
    fn up_to_date_and_failed_checks() {
        let installer = MockInstaller {
            managed: true,
            ..Default::default()
        };
        let t = transport("v0.1.0", false);
        assert_eq!(codes(&drive(&[Command::Check], t, &installer)), [0, 1, 2]);
        let offline = MockTransport::default();
        let snaps = drive(&[Command::Check], offline, &installer);
        assert_eq!(codes(&snaps), [0, 1, 8]);
        assert_eq!(snaps[2].state.error().unwrap().kind, ErrorKind::Network);
    }

    #[test]
    fn click_runs_download_verify_launch_once() {
        let installer = MockInstaller {
            managed: true,
            ..Default::default()
        };
        let t = transport("v0.2.0", false);
        let snaps = drive(&[Command::Check, Command::Install], t, &installer);
        let last = snaps.last().unwrap();
        assert!(last.quit, "app must quit once the setup runs");
        assert_eq!(last.state.code(), 7);
        let states = codes(&snaps);
        for expected in [4, 5, 6, 7] {
            assert!(states.contains(&expected), "{states:?}");
        }
        assert_eq!(installs(&installer), 1);
        let launched = installer.launched.lock().unwrap();
        assert_eq!(launched[0].name, "nexpanel-0.2.0-windows-x64-setup.exe");
        assert_eq!(launched[0].data, setup_exe());
        assert!(snaps[..snaps.len() - 1].iter().all(|s| !s.quit));
    }

    #[test]
    fn install_without_a_known_update_does_nothing() {
        let installer = MockInstaller {
            managed: true,
            ..Default::default()
        };
        let t = transport("v0.2.0", false);
        let snaps = drive(&[Command::Install], t, &installer);
        assert_eq!(codes(&snaps), [0]);
        assert_eq!(installs(&installer), 0);
    }

    #[test]
    fn tampered_download_is_never_installed() {
        let installer = MockInstaller {
            managed: true,
            ..Default::default()
        };
        let t = transport("v0.2.0", true);
        let snaps = drive(&[Command::Check, Command::Install], t, &installer);
        let last = snaps.last().unwrap();
        assert_eq!(last.state.error().unwrap().kind, ErrorKind::HashMismatch);
        assert!(!last.quit);
        assert_eq!(installs(&installer), 0);
    }

    #[test]
    fn checksum_of_another_file_is_never_installed() {
        let installer = MockInstaller {
            managed: true,
            ..Default::default()
        };
        let release = test_release("v0.2.0");
        // Valid hash of the setup, but listed for the zip.
        let line = format!("{}  {}", sha256::hex_digest(&setup_exe()), release.zip.name);
        let t = transport("v0.2.0", false).with(&release.setup_sha256.url, Ok(line.into_bytes()));
        let snaps = drive(&[Command::Check, Command::Install], t, &installer);
        assert_eq!(
            snaps.last().unwrap().state.error().unwrap().kind,
            ErrorKind::HashMismatch
        );
        assert_eq!(installs(&installer), 0);
    }

    #[test]
    fn unmanaged_install_fails_before_downloading() {
        let installer = MockInstaller {
            managed: false,
            ..Default::default()
        };
        let t = transport("v0.2.0", false);
        let snaps = drive(&[Command::Check, Command::Install], t, &installer);
        assert!(!snaps[0].can_install);
        assert_eq!(
            snaps.last().unwrap().state.error().unwrap().kind,
            ErrorKind::NotInstalled
        );
        assert_eq!(installs(&installer), 0);
    }

    #[test]
    fn launch_failure_is_reported_and_retryable() {
        let installer = MockInstaller {
            managed: true,
            fail_launch: true,
            ..Default::default()
        };
        let snaps = drive(
            &[Command::Check, Command::Install],
            transport("v0.2.0", false),
            &installer,
        );
        let last = snaps.last().unwrap();
        assert_eq!(last.state.error().unwrap().kind, ErrorKind::InstallFailed);
        assert!(!last.quit, "no quit when the setup did not start");
        assert!(last.view().can_install);
    }

    #[test]
    fn launch_errors_map_to_ui_kinds() {
        let denied = launch_error("x", &io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(denied.kind, ErrorKind::NoWritePermission);
        let other = launch_error("x", &io::Error::other("spawn"));
        assert_eq!(other.kind, ErrorKind::InstallFailed);
    }

    #[test]
    fn cleanup_runs_first() {
        let installer = MockInstaller {
            managed: true,
            ..Default::default()
        };
        drive(&[], transport("v0.1.0", false), &installer);
        assert_eq!(installer.calls.lock().unwrap()[0], "cleanup");
    }

    #[test]
    fn cancel_flag_aborts_the_download() {
        let installer = MockInstaller {
            managed: true,
            ..Default::default()
        };
        let (tx, rx) = mpsc::channel();
        let (out, snapshots) = mpsc::channel();
        tx.send(Command::Check).unwrap();
        tx.send(Command::Install).unwrap();
        tx.send(Command::Shutdown).unwrap();
        let cancel = AtomicBool::new(true);
        run(
            &rx,
            &out,
            &cancel,
            &Version::parse("0.1.0").unwrap(),
            true,
            || Ok(Box::new(transport("v0.2.0", false)) as Box<dyn Transport>),
            &&installer,
        );
        drop(out);
        let snaps: Vec<_> = snapshots.iter().collect();
        assert_eq!(snaps.last().unwrap().state.code(), 8);
        assert_eq!(installs(&installer), 0);
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;
    use crate::update::release::test_release;

    fn snap(state: State, can_install: bool) -> Snapshot {
        Snapshot {
            state,
            can_install,
            quit: false,
        }
    }

    #[test]
    fn install_button_only_when_an_update_can_be_installed_now() {
        let r = test_release("v0.2.0");
        assert!(snap(State::Available(r.clone()), true).view().can_install);
        // Not a managed install: shown as available, but no button.
        let v = snap(State::Available(r.clone()), false).view();
        assert!(!v.can_install && !v.managed && v.version == "0.2.0");
        for state in [State::Idle, State::UpToDate, State::Checking] {
            assert!(!snap(state, true).view().can_install);
        }
        let busy = State::Downloading {
            release: r.clone(),
            done: 5,
            total: Some(10),
        };
        let v = snap(busy, true).view();
        assert!(v.busy && !v.can_install && v.progress == 50 && v.state == 4);
        let verifying = snap(State::Verifying(r.clone()), true).view();
        assert!(verifying.busy && verifying.progress == -1);
    }

    #[test]
    fn failed_install_can_be_retried_but_failed_restart_cannot() {
        let r = test_release("v0.2.0");
        let failed = |kind| State::Error {
            error: UpdateError::new(kind, "detail"),
            retry: Some(r.clone()),
        };
        let v = snap(failed(ErrorKind::HashMismatch), true).view();
        assert!(
            v.can_install
                && v.error_kind == ErrorKind::HashMismatch.code()
                && v.error_detail == "detail"
        );
        assert!(
            !snap(failed(ErrorKind::RestartFailed), true)
                .view()
                .can_install
        );
        // A failed check has nothing to install.
        let check_failed = State::Error {
            error: UpdateError::new(ErrorKind::Network, "x"),
            retry: None,
        };
        assert!(!snap(check_failed, true).view().can_install);
    }
}
