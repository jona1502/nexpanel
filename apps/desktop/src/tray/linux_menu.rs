//! Content of the context menu and the mapping of its entries to events. Pure, so the tests run
//! on every host; `linux.rs` turns it into the StatusNotifierItem menu.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
use super::TrayEvent;

/// The entries that do something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    Open,
    Settings,
    Autostart,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Entry {
        id: Id,
        label: &'static str,
        /// `Some` for an entry with a check mark.
        checked: Option<bool>,
    },
    Separator,
}

/// The menu in the order of the Windows tray menu; `autostart_label` is the system's wording
/// (`platform::UI.tray_autostart`).
pub fn layout(autostart_label: &'static str, autostart_on: bool) -> Vec<Item> {
    let entry = |id, label, checked| Item::Entry { id, label, checked };
    vec![
        entry(Id::Open, "Öffnen", None),
        Item::Separator,
        entry(Id::Settings, "Einstellungen", None),
        entry(Id::Autostart, autostart_label, Some(autostart_on)),
        Item::Separator,
        entry(Id::Quit, "Beenden", None),
    ]
}

pub fn event(id: Id) -> TrayEvent {
    match id {
        Id::Open => TrayEvent::Open,
        Id::Settings => TrayEvent::Settings,
        Id::Autostart => TrayEvent::ToggleAutostart,
        Id::Quit => TrayEvent::Quit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(items: &[Item]) -> Vec<&'static str> {
        items
            .iter()
            .map(|item| match item {
                Item::Entry { label, .. } => *label,
                Item::Separator => "-",
            })
            .collect()
    }

    #[test]
    fn the_menu_has_the_windows_order_and_the_system_wording() {
        let items = layout("Bei der Anmeldung starten", false);
        assert_eq!(
            labels(&items),
            [
                "Öffnen",
                "-",
                "Einstellungen",
                "Bei der Anmeldung starten",
                "-",
                "Beenden"
            ]
        );
    }

    #[test]
    fn only_the_autostart_entry_has_a_check_mark_that_follows_the_state() {
        for on in [false, true] {
            let checks: Vec<_> = layout("x", on)
                .into_iter()
                .filter_map(|item| match item {
                    Item::Entry { id, checked, .. } => Some((id, checked)),
                    Item::Separator => None,
                })
                .collect();
            assert_eq!(
                checks,
                [
                    (Id::Open, None),
                    (Id::Settings, None),
                    (Id::Autostart, Some(on)),
                    (Id::Quit, None)
                ]
            );
        }
    }

    #[test]
    fn entries_map_to_the_events_of_the_windows_menu() {
        assert_eq!(event(Id::Open), TrayEvent::Open);
        assert_eq!(event(Id::Settings), TrayEvent::Settings);
        assert_eq!(event(Id::Autostart), TrayEvent::ToggleAutostart);
        assert_eq!(event(Id::Quit), TrayEvent::Quit);
    }
}
