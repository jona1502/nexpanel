//! Linux side of the NexSearch window: starting an app from its `.desktop` file, the clipboard
//! and the placement. The decisions are pure and tested in `nexsearch::desktop_source`; this
//! module only does the system calls.
use crate::{
    config::SearchPosition,
    nexsearch::{desktop_entry, desktop_source},
};
use std::{cell::RefCell, os::unix::process::CommandExt, path::Path, process::Stdio};

/// Starts the application of the `.desktop` file `path`: the `Exec` line without a shell
/// (see `desktop_entry`), detached into its own process group so closing NexPanel or a Ctrl+C in
/// the terminal that started it does not reach the app, with the standard streams closed. The
/// exit of the app is only logged; a failing start is the returned error.
pub fn launch(path: &Path) -> Result<(), String> {
    let locales = desktop_entry::locales_from_env(|name| std::env::var(name).ok());
    let mut plan = desktop_source::plan_from_file(path, &locales)?;
    // A `Path=` that does not exist would fail the start; the app may not need it.
    plan.working_dir = plan.working_dir.filter(|dir| Path::new(dir).is_dir());
    let program = plan.argv[0].clone();
    let mut command = desktop_source::command(&plan);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = command
        .spawn()
        .map_err(|error| format!("{program}: {error}"))?;
    // Collects the exit status so the child does not stay a zombie for as long as NexPanel runs.
    let reaper = std::thread::Builder::new()
        .name("nexpanel-launch".into())
        .stack_size(64 * 1024)
        .spawn(move || match child.wait() {
            Ok(status) if !status.success() => {
                log::warn!("{program} beendet mit {status}");
            }
            Ok(_) => {}
            Err(error) => log::warn!("{program}: Warten fehlgeschlagen: {error}"),
        });
    if let Err(error) = reaper {
        // The app runs; only its exit status is never collected.
        log::warn!("Launch-Thread nicht startbar: {error}");
    }
    Ok(())
}

thread_local! {
    /// One connection for the whole session: on X11 the clipboard content is served by this
    /// process, so it must stay alive after `copy_text` returns (arboard keeps a server thread
    /// behind it and hands the text to a clipboard manager when it is dropped).
    static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
}

/// Puts `text` on the clipboard. Call it on the UI thread.
pub fn copy_text(text: &str) -> Result<(), String> {
    CLIPBOARD.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(arboard::Clipboard::new().map_err(|error| error.to_string())?);
        }
        let clipboard = slot.as_mut().ok_or("Zwischenablage nicht verfügbar")?;
        clipboard
            .set_text(text.to_owned())
            .map_err(|error| error.to_string())
    })
}

/// Placement follows with 4.4.
pub fn place_on_cursor_monitor(_: &slint::Window, _: f32, _: SearchPosition) {}
