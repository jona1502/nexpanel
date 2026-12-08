//! Linux tray: a StatusNotifierItem (`ksni`, D-Bus through zbus, no GTK, no libappindicator) with
//! a dbusmenu context menu. KDE Plasma shows it natively, Ubuntu's GNOME through its bundled
//! AppIndicator extension; a vanilla GNOME without it has no tray (see below).
//!
//! The service runs on its own thread (`nexpanel-tray`) because `spawn` talks to the bus and
//! must not block the UI. Its callbacks hand events to the UI thread through `linux_bridge`, so
//! the handler of `TrayHost::new` runs there exactly like with the Windows host. `TrayHost::new`
//! never fails: without a session bus, a watcher or a host it logs and the app runs on with
//! `available() == false`, which makes `main` open the panel at start (the tray is the only way
//! to open it otherwise; a second start or the NexSearch hotkey still work).
//!
//! Dropping the host stops the service (`Handle::shutdown`) and joins the thread, with a limit.
use super::{
    TrayEvent,
    linux_bridge::{self, emit},
    linux_icon::{self, Pixmap},
    linux_menu::{self, Id, Item},
    linux_resume,
};
use crate::platform::{self, Notifier, SystemNotifier, TRAY_ICON_PNGS, UI};
use ksni::{
    MenuItem, OfflineReason, ToolTip,
    blocking::TrayMethods,
    menu::{CheckmarkItem, StandardItem},
};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

const TIP: &str = "NexPanel – Systemsteuerung";
/// How long `new` waits for the first answer of the bus.
const START_WAIT: Duration = Duration::from_secs(3);
/// How long `Drop` waits for the service thread before it lets go of it.
const STOP_WAIT: Duration = Duration::from_secs(2);

/// State the UI side reads: did the service start, and is a watcher there to show the icon.
struct Status {
    running: AtomicBool,
    /// False while no `org.kde.StatusNotifierWatcher` is on the bus (vanilla GNOME).
    watcher: AtomicBool,
}

struct Sni {
    icons: Vec<ksni::Icon>,
    autostart: bool,
    status: Arc<Status>,
}

impl ksni::Tray for Sni {
    fn id(&self) -> String {
        "nexpanel".into()
    }

    fn title(&self) -> String {
        TIP.into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: TIP.into(),
            ..Default::default()
        }
    }

    /// Left click. The host's idea of where it happened is a hint for the popup placement.
    fn activate(&mut self, x: i32, y: i32) {
        platform::note_tray_click(x, y);
        emit(TrayEvent::Toggle);
    }

    /// The menu is about to open: refresh the check mark from the live setting.
    fn menu_about_to_show(&mut self) {
        if let Some(on) = linux_bridge::query_autostart() {
            self.autostart = on;
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        linux_menu::layout(UI.tray_autostart, self.autostart)
            .into_iter()
            .map(|item| match item {
                Item::Separator => MenuItem::Separator,
                Item::Entry {
                    id,
                    label,
                    checked: None,
                } => StandardItem {
                    label: label.into(),
                    activate: Box::new(move |_: &mut Self| emit(linux_menu::event(id))),
                    ..Default::default()
                }
                .into(),
                Item::Entry {
                    id,
                    label,
                    checked: Some(checked),
                } => CheckmarkItem {
                    label: label.into(),
                    checked,
                    activate: Box::new(move |this: &mut Self| {
                        if id == Id::Autostart {
                            // Shown at once; the next opening reads the real state again.
                            this.autostart = !this.autostart;
                        }
                        emit(linux_menu::event(id));
                    }),
                    ..Default::default()
                }
                .into(),
            })
            .collect()
    }

    fn watcher_offline(&self, reason: OfflineReason) -> bool {
        log::warn!("Kein StatusNotifierWatcher: das Tray-Icon ist unsichtbar ({reason:?})");
        self.status.watcher.store(false, Ordering::Release);
        // Keep running: the watcher may come back (extension enabled, shell restarted).
        true
    }

    fn watcher_online(&self) {
        log::info!("StatusNotifierWatcher ist da, das Tray-Icon erscheint");
        self.status.watcher.store(true, Ordering::Release);
    }
}

pub struct TrayHost {
    status: Arc<Status>,
    /// Closing it (or sending) tells the service thread to shut the service down.
    stop: Option<mpsc::Sender<()>>,
    /// Signalled when the service thread has ended.
    stopped: mpsc::Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl TrayHost {
    /// Must be called on the UI thread; `handler` and `autostart` (current autostart state for
    /// the menu check mark) run there. Never fails: see the module documentation.
    pub fn new(
        handler: Box<dyn Fn(TrayEvent)>,
        autostart: Box<dyn Fn() -> bool>,
    ) -> Result<Self, std::io::Error> {
        let autostart: linux_bridge::AutostartState = Rc::from(autostart);
        linux_bridge::install(Rc::from(handler), autostart);
        linux_resume::start();
        let status = Arc::new(Status {
            running: AtomicBool::new(false),
            watcher: AtomicBool::new(true),
        });
        let (stop, stop_requested) = mpsc::channel::<()>();
        let (stopped_signal, stopped) = mpsc::channel::<()>();
        let (ready_signal, ready) = mpsc::channel::<()>();
        let tray = Sni {
            icons: linux_icon::pixmaps(&TRAY_ICON_PNGS)
                .into_iter()
                .map(
                    |Pixmap {
                         width,
                         height,
                         argb,
                     }| ksni::Icon {
                        width,
                        height,
                        data: argb,
                    },
                )
                .collect(),
            autostart: linux_bridge::autostart_now().unwrap_or(false),
            status: status.clone(),
        };
        let service_status = status.clone();
        let thread = std::thread::Builder::new()
            .name("nexpanel-tray".into())
            .spawn(move || {
                run_service(tray, &service_status, &ready_signal, &stop_requested);
                let _ = stopped_signal.send(());
            });
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                log::warn!("Tray-Thread nicht startbar, kein Tray-Icon: {error}");
                None
            }
        };
        if thread.is_some() && ready.recv_timeout(START_WAIT).is_err() {
            log::warn!("Tray-Dienst antwortet nicht innerhalb von {START_WAIT:?}");
        }
        Ok(Self {
            status,
            stop: Some(stop),
            stopped,
            thread,
        })
    }

    /// True if the icon can be seen: the service runs and a watcher takes it. False on a desktop
    /// without StatusNotifierItem support (vanilla GNOME) and without a session bus.
    pub fn available(&self) -> bool {
        self.status.running.load(Ordering::Acquire) && self.status.watcher.load(Ordering::Acquire)
    }

    /// Notification through the desktop's notification server; see [`notify`].
    pub fn notify(&self, title: &str, text: &str) -> bool {
        notify(title, text)
    }
}

/// The body of the service thread: connect, report, wait for the stop request, shut down.
fn run_service(
    tray: Sni,
    status: &Status,
    ready: &mpsc::Sender<()>,
    stop_requested: &mpsc::Receiver<()>,
) {
    // `assume_sni_available`: a missing watcher is no failure, it may appear later (see
    // `watcher_offline`); only a broken bus is one.
    match tray.assume_sni_available(true).spawn() {
        Ok(handle) => {
            status.running.store(true, Ordering::Release);
            let _ = ready.send(());
            // Returns when the host asks to stop (message) or is gone (channel closed).
            let _ = stop_requested.recv();
            status.running.store(false, Ordering::Release);
            handle.shutdown().wait();
        }
        Err(error) => {
            log::warn!("Tray-Icon nicht möglich (kein D-Bus-Sitzungsbus?): {error}");
            let _ = ready.send(());
        }
    }
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        linux_bridge::clear();
        drop(self.stop.take());
        let Some(thread) = self.thread.take() else {
            return;
        };
        match self.stopped.recv_timeout(STOP_WAIT) {
            Ok(()) => {
                let _ = thread.join();
            }
            // The service hangs on the bus; the connection closes with the process.
            Err(_) => log::warn!("Tray-Thread beendet sich nicht, wird freigegeben"),
        }
    }
}

/// Click on the notification: opens the timer tab like the Windows balloon click.
pub fn notification_clicked() {
    emit(TrayEvent::NotificationClicked);
}

/// Notification through `org.freedesktop.Notifications`; false if it could not be shown.
pub fn notify(title: &str, text: &str) -> bool {
    SystemNotifier::notify(title, text)
}

/// The popup is not tied to a tray icon rectangle on Linux (StatusNotifierItem has none).
pub fn icon_rect() -> Option<platform::Area> {
    None
}

/// Whether `window` has the input focus is not asked of the compositor: an unknown state counts
/// as focused so a failed lookup never closes the popup. Focus loss reaches the app as
/// `WindowEvent::Focused(false)` instead.
pub fn is_foreground(_: &slint::Window) -> bool {
    true
}

/// There is no icon rectangle to hit-test, so no press on it can be told: the popup state
/// machine falls back to its time window after a blur.
pub fn tray_pressed() -> bool {
    false
}
