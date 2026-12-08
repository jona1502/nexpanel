//! Desktop notifications through `org.freedesktop.Notifications` on the session bus (zbus, no
//! `libnotify`). A worker thread owns the connection and the calls, so the UI thread never waits
//! longer than [`REPLY_WAIT`] for a hanging notification server; a second thread listens for the
//! `ActionInvoked` signal and reports a click on our notification as
//! `TrayEvent::NotificationClicked`.
//!
//! Both threads live as long as the process: a blocking signal iterator cannot be interrupted,
//! and the bus connection closes with the process. Without a session bus or a notification
//! server every call just returns `false` (the caller then plays the alarm sound).
use super::notification::{self, Notification};
use std::{
    collections::HashMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::Duration,
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::Value,
};

const DESTINATION: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const INTERFACE: &str = "org.freedesktop.Notifications";
/// How long `send` waits for the server's answer before it reports a failure.
const REPLY_WAIT: Duration = Duration::from_millis(1500);

struct Request {
    title: String,
    text: String,
    reply: mpsc::Sender<bool>,
}

/// Shows a notification; true if the server accepted it. Never panics, never blocks longer
/// than [`REPLY_WAIT`].
pub fn send(title: &str, text: &str) -> bool {
    static WORKER: OnceLock<Option<mpsc::Sender<Request>>> = OnceLock::new();
    let Some(worker) = WORKER.get_or_init(start_worker) else {
        return false;
    };
    let (reply, answer) = mpsc::channel();
    let request = Request {
        title: title.to_owned(),
        text: text.to_owned(),
        reply,
    };
    worker.send(request).is_ok() && answer.recv_timeout(REPLY_WAIT).unwrap_or(false)
}

fn start_worker() -> Option<mpsc::Sender<Request>> {
    let (sender, requests) = mpsc::channel::<Request>();
    let spawned = std::thread::Builder::new()
        .name("nexpanel-notify".into())
        .spawn(move || run(requests));
    match spawned {
        Ok(_) => Some(sender),
        Err(error) => {
            log::warn!("Benachrichtigungs-Thread nicht startbar: {error}");
            None
        }
    }
}

/// The worker: connects when the first request arrives and again after a failed one.
fn run(requests: mpsc::Receiver<Request>) {
    let last = Arc::new(AtomicU32::new(0));
    let mut proxy: Option<Proxy<'static>> = None;
    for request in requests {
        if proxy.is_none() {
            proxy = connect(&last);
        }
        let shown = proxy.as_ref().is_some_and(|proxy| {
            match notify(
                proxy,
                &request.title,
                &request.text,
                last.load(Ordering::Acquire),
            ) {
                Ok(id) => {
                    last.store(id, Ordering::Release);
                    true
                }
                Err(error) => {
                    log::warn!("Benachrichtigung fehlgeschlagen: {error}");
                    false
                }
            }
        });
        if !shown {
            // The bus or the server may be gone: connect afresh next time.
            proxy = None;
        }
        let _ = request.reply.send(shown);
    }
}

fn connect(last: &Arc<AtomicU32>) -> Option<Proxy<'static>> {
    let connection = Connection::session()
        .inspect_err(|error| log::warn!("Kein D-Bus-Sitzungsbus für Benachrichtigungen: {error}"))
        .ok()?;
    let proxy = Proxy::new(&connection, DESTINATION, PATH, INTERFACE)
        .inspect_err(|error| log::warn!("Benachrichtigungsdienst nicht erreichbar: {error}"))
        .ok()?;
    listen_for_clicks(&proxy, last);
    Some(proxy)
}

/// Starts the thread that turns `ActionInvoked` signals into click events.
fn listen_for_clicks(proxy: &Proxy<'static>, last: &Arc<AtomicU32>) {
    let signals = match proxy.receive_signal("ActionInvoked") {
        Ok(signals) => signals,
        Err(error) => {
            log::warn!("Klicks auf Benachrichtigungen nicht abonnierbar: {error}");
            return;
        }
    };
    let last = last.clone();
    let spawned = std::thread::Builder::new()
        .name("nexpanel-notify-clicks".into())
        .spawn(move || {
            for message in signals {
                let Ok((id, key)) = message.body().deserialize::<(u32, String)>() else {
                    continue;
                };
                let ours = Some(last.load(Ordering::Acquire)).filter(|id| *id != 0);
                if notification::is_click(ours, id, &key) {
                    crate::tray::notification_clicked();
                }
            }
        });
    if let Err(error) = spawned {
        log::warn!("Klick-Thread nicht startbar: {error}");
    }
}

fn notify(proxy: &Proxy<'_>, title: &str, text: &str, replaces: u32) -> zbus::Result<u32> {
    let Notification {
        replaces_id,
        summary,
        body,
        actions,
        expire_timeout,
    } = notification::build(title, text, replaces);
    let hints: HashMap<&str, Value<'_>> = HashMap::from([
        ("desktop-entry", Value::from(notification::DESKTOP_ENTRY)),
        ("sound-name", Value::from(notification::SOUND_NAME)),
    ]);
    proxy.call(
        "Notify",
        &(
            notification::APP_NAME,
            replaces_id,
            "",
            summary,
            body,
            actions,
            hints,
            expire_timeout,
        ),
    )
}
