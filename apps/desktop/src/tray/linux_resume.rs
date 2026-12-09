//! Resume from suspend: logind announces it on the system bus as `PrepareForSleep(false)`. The
//! listener thread lives as long as the process, a blocking signal iterator cannot be
//! interrupted; after the tray host is gone its events are dropped by the bridge. Without a
//! system bus or logind it logs once and ends.
use super::{linux_bridge, linux_bridge::sleep_event};
use zbus::blocking::{Connection, Proxy};

/// Starts the listener thread. Never fails the caller.
pub fn start() {
    let spawned = std::thread::Builder::new()
        .name("nexpanel-resume".into())
        .spawn(listen);
    if let Err(error) = spawned {
        log::warn!("Standby-Überwachung nicht startbar: {error}");
    }
}

fn listen() {
    let signals = Connection::system()
        .and_then(|connection| {
            Proxy::new(
                &connection,
                "org.freedesktop.login1",
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
            )
        })
        .and_then(|proxy| proxy.receive_signal("PrepareForSleep"));
    let signals = match signals {
        Ok(signals) => signals,
        Err(error) => {
            log::warn!(
                "Kein Standby-Signal von logind (Timer prüfen sich nach dem Aufwachen später): {error}"
            );
            return;
        }
    };
    for message in signals {
        if let Ok(preparing) = message.body().deserialize::<bool>()
            && let Some(event) = sleep_event(preparing)
        {
            linux_bridge::emit(event);
        }
    }
}
