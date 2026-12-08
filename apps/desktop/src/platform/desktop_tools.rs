//! Alarm sound and error dialogs on Linux go through small desktop tools that may or may not be
//! installed (`canberra-gtk-play`, `paplay`, `zenity`, `kdialog`, `notify-send`). This module
//! builds the command lines and starts the first one that exists; it is `std`-only and the
//! command lists are pure, so they are tested on every host without playing or showing anything.
use std::{
    ffi::OsStr,
    process::{Child, Command, Stdio},
};

/// One external program and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub program: String,
    pub args: Vec<String>,
}
impl Tool {
    fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(|a| (*a).into()).collect(),
        }
    }
}

/// freedesktop sound theme "bell", the Linux counterpart of `MessageBeep`.
const BELL_FILE: &str = "/usr/share/sounds/freedesktop/stereo/bell.oga";

/// Sound players in order of preference: the event sound of the active theme first, then the
/// theme file through PulseAudio/PipeWire clients.
pub fn alarm_tools() -> Vec<Tool> {
    vec![
        Tool::new("canberra-gtk-play", &["-i", "bell"]),
        Tool::new("paplay", &[BELL_FILE]),
        Tool::new("pw-play", &[BELL_FILE]),
    ]
}

/// Error dialog tools in order of preference. Arguments are separate values, never a shell
/// string, so the message cannot inject anything; `zenity` is told not to read it as markup.
pub fn dialog_tools(title: &str, text: &str) -> Vec<Tool> {
    vec![
        Tool::new(
            "zenity",
            &["--error", "--no-markup", "--title", title, "--text", text],
        ),
        Tool::new("kdialog", &["--title", title, "--error", text]),
        Tool::new(
            "notify-send",
            &["--urgency=critical", "--app-name=NexPanel", title, text],
        ),
    ]
}

/// True if a graphical session is reachable: a dialog tool would otherwise only fail.
pub fn display_available(display: Option<&OsStr>, wayland: Option<&OsStr>) -> bool {
    [display, wayland]
        .into_iter()
        .flatten()
        .any(|value| !value.is_empty())
}

/// Starts the first tool that can be launched (a missing program is skipped) with all three
/// standard streams closed. `None` if none could be started.
pub fn spawn_first(tools: &[Tool]) -> Option<Child> {
    tools.iter().find_map(|tool| {
        Command::new(&tool.program)
            .args(&tool.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    })
}

/// Plays the alarm sound without waiting for it. Falls back to the terminal bell.
// Only the Linux backend calls it; elsewhere the module exists for its tests.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn play_alarm() {
    match spawn_first(&alarm_tools()) {
        // Reap the player in the background so it does not stay a zombie.
        Some(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        None => {
            use std::io::Write;
            let _ = std::io::stderr().write_all(b"\x07");
        }
    }
}

/// Shows `text` in a dialog and waits until it is closed (the caller is about to exit). The text
/// always goes to stderr as well. Without a graphical session or a dialog tool that is all.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn show_error(title: &str, text: &str) {
    eprintln!("{title}: {text}");
    let display = std::env::var_os("DISPLAY");
    let wayland = std::env::var_os("WAYLAND_DISPLAY");
    if !display_available(display.as_deref(), wayland.as_deref()) {
        return;
    }
    if let Some(mut child) = spawn_first(&dialog_tools(title, text)) {
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alarm_prefers_the_theme_event_then_the_bell_file() {
        let tools = alarm_tools();
        assert_eq!(tools[0].program, "canberra-gtk-play");
        assert_eq!(tools[0].args, ["-i", "bell"]);
        assert!(tools[1..].iter().all(|t| t.args == [BELL_FILE]));
        assert!(tools.iter().all(|t| !t.program.contains('/')));
    }

    #[test]
    fn dialog_text_is_one_argument_and_never_shell_parsed() {
        let nasty = "Fehler; rm -rf ~ \"x\" $(id) <b>fett</b>";
        let tools = dialog_tools("Titel", nasty);
        assert_eq!(tools[0].program, "zenity");
        assert!(tools[0].args.contains(&"--no-markup".to_string()));
        for tool in &tools {
            assert_eq!(
                tool.args.iter().filter(|a| a.as_str() == nasty).count(),
                1,
                "{}",
                tool.program
            );
            assert!(tool.args.contains(&"Titel".to_string()), "{}", tool.program);
        }
        assert_eq!(
            tools.iter().map(|t| t.program.as_str()).collect::<Vec<_>>(),
            ["zenity", "kdialog", "notify-send"]
        );
    }

    #[test]
    fn graphical_session_needs_a_non_empty_display_variable() {
        let value = OsStr::new(":0");
        assert!(display_available(Some(value), None));
        assert!(display_available(None, Some(OsStr::new("wayland-0"))));
        assert!(!display_available(None, None));
        assert!(!display_available(
            Some(OsStr::new("")),
            Some(OsStr::new(""))
        ));
    }

    #[test]
    fn first_launchable_tool_wins_and_missing_ones_are_skipped() {
        let missing = Tool::new("nexpanel-no-such-tool-7f3a", &[]);
        let exe = std::env::current_exe().unwrap();
        // The test binary itself is a harmless program that exits 0 with `--list`.
        let present = Tool::new(exe.to_str().unwrap(), &["--list"]);
        let mut child = spawn_first(&[missing.clone(), present]).expect("second tool starts");
        assert!(child.wait().unwrap().success());
        assert!(spawn_first(&[missing.clone(), missing]).is_none());
        assert!(spawn_first(&[]).is_none());
    }
}
