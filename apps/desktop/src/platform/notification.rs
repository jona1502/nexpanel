//! The arguments of a desktop notification (`org.freedesktop.Notifications.Notify`) and the
//! decision whether a signal is a click on ours. Pure, so the tests run on every host; the D-Bus
//! client is `linux_notify`.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

/// Shown by some servers next to the text.
pub const APP_NAME: &str = "NexPanel";
/// The `.desktop` file that identifies the app to the shell (icon, per-app settings).
pub const DESKTOP_ENTRY: &str = "nexpanel";
/// The action a click on the notification itself triggers (not an extra button).
pub const DEFAULT_ACTION: &str = "default";
/// Name from the freedesktop sound theme specification for an elapsed timer; servers that play
/// sounds use it, the others ignore the hint.
pub const SOUND_NAME: &str = "alarm-clock-elapsed";

/// What the `Notify` call carries, minus the hints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub replaces_id: u32,
    pub summary: String,
    pub body: String,
    /// Alternating action key and label.
    pub actions: Vec<String>,
    /// `-1`: the server's default.
    pub expire_timeout: i32,
}

/// D-Bus strings must not contain NUL, and other control characters only garble the banner
/// (newlines stay: a body may have several lines).
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// The notification for `title` and `text`. `replaces` is the id the server gave the previous
/// one, so a second timer replaces the first banner instead of stacking up (0 = new).
pub fn build(title: &str, text: &str, replaces: u32) -> Notification {
    Notification {
        replaces_id: replaces,
        summary: clean(title),
        body: clean(text),
        actions: vec![DEFAULT_ACTION.into(), "Öffnen".into()],
        expire_timeout: -1,
    }
}

/// Is an `ActionInvoked(id, action_key)` signal the click on the notification `ours`?
/// Signals of other applications' notifications arrive on the same bus.
pub fn is_click(ours: Option<u32>, id: u32, action_key: &str) -> bool {
    ours == Some(id) && action_key == DEFAULT_ACTION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_action_is_the_click() {
        let n = build("NexPanel", "Timer abgelaufen", 0);
        assert_eq!(n.actions, [DEFAULT_ACTION, "Öffnen"]);
        assert_eq!(n.summary, "NexPanel");
        assert_eq!(n.body, "Timer abgelaufen");
        assert_eq!(n.expire_timeout, -1);
        assert_eq!(n.replaces_id, 0);
        assert_eq!(build("a", "b", 7).replaces_id, 7);
    }

    #[test]
    fn control_characters_never_reach_the_bus() {
        assert_eq!(clean("a\0b\u{7}c\u{1b}[0m"), "abc[0m");
        assert_eq!(clean("zwei\nZeilen\tTab"), "zwei\nZeilen\tTab");
        assert_eq!(clean("Größe – ok"), "Größe – ok");
        assert_eq!(clean(""), "");
    }

    #[test]
    fn only_our_default_action_counts_as_a_click() {
        assert!(is_click(Some(5), 5, "default"));
        assert!(!is_click(Some(5), 6, "default"), "another notification");
        assert!(!is_click(Some(5), 5, "other"), "another action");
        assert!(!is_click(None, 5, "default"), "none shown yet");
        assert!(!is_click(Some(5), 5, ""));
    }
}
