//! XDG autostart (`$XDG_CONFIG_HOME/autostart/nexpanel.desktop`) for the Linux backend.
//!
//! Everything here takes the file path as an argument and uses only `std`, so the logic is
//! tested on every host against a temporary directory. The real path is resolved in
//! `platform/linux.rs`; nothing in this module touches the user's real autostart folder by
//! itself, and nothing writes unless `write_at`/`restore_at` is called on an explicit command.
use std::{
    io,
    path::{Path, PathBuf},
};

/// File name inside `$XDG_CONFIG_HOME/autostart/`.
pub const FILE_NAME: &str = "nexpanel.desktop";

/// `<config home>/autostart/nexpanel.desktop`.
pub fn entry_path(config_home: &Path) -> PathBuf {
    config_home.join("autostart").join(FILE_NAME)
}

/// `Exec=` value for `exe`: the path in double quotes plus `--background`. Quoting follows the
/// Desktop Entry spec on both levels: inside quotes `"`, `` ` ``, `$` and `\` get a backslash,
/// and every backslash of a file value is doubled again; `%` becomes `%%` (field codes).
pub fn exec_command(exe: &str) -> io::Result<String> {
    if exe.contains(['\n', '\r']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Pfad der Anwendung enthält einen Zeilenumbruch",
        ));
    }
    let mut command = String::from("\"");
    for c in exe.chars() {
        match c {
            '"' | '`' | '$' => {
                command.push_str("\\\\");
                command.push(c);
            }
            '\\' => command.push_str("\\\\\\\\"),
            '%' => command.push_str("%%"),
            c => command.push(c),
        }
    }
    command.push_str("\" --background");
    Ok(command)
}

/// Content of the autostart file for `exe`.
pub fn desktop_entry(exe: &str) -> io::Result<String> {
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=NexPanel\n\
         Comment=NexPanel im Tray starten\n\
         Icon=nexpanel\n\
         Exec={}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        exec_command(exe)?
    ))
}

/// Value of `key` in the `[Desktop Entry]` group (first occurrence, comments skipped).
fn entry_value<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    let mut in_entry = false;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim());
        }
    }
    None
}

/// True if `content` is an autostart entry that starts exactly what enabling would write for
/// `exe` (other path, other quoting or a missing `--background` count as not active) and is not
/// switched off by `Hidden=true` or `X-GNOME-Autostart-enabled=false` (set by desktop tools).
pub fn entry_active(content: &str, exe: &str) -> bool {
    let Ok(wanted) = exec_command(exe) else {
        return false;
    };
    entry_value(content, "Exec") == Some(wanted.as_str())
        && entry_value(content, "Hidden") != Some("true")
        && entry_value(content, "X-GNOME-Autostart-enabled") != Some("false")
}

/// Raw content of the file, `None` if it does not exist.
pub fn saved_at(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// True if the file at `path` is an active entry for `exe`.
pub fn read_at(path: &Path, exe: &str) -> io::Result<bool> {
    Ok(saved_at(path)?.is_some_and(|content| entry_active(&content, exe)))
}

/// Writes (`true`) or removes (`false`) the entry. A missing file is fine when removing.
pub fn write_at(path: &Path, exe: &str, enabled: bool) -> io::Result<()> {
    if enabled {
        replace(path, &desktop_entry(exe)?)
    } else {
        remove(path)
    }
}

/// Puts the file back exactly as `saved_at` returned it (`None` = no file).
pub fn restore_at(path: &Path, saved: Option<String>) -> io::Result<()> {
    match saved {
        Some(content) => replace(path, &content),
        None => remove(path),
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Creates the folder if needed and replaces the file in one step (temporary file + rename),
/// so a crash never leaves half a file for the session manager to read.
fn replace(path: &Path, content: &str) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Autostart-Pfad ohne Ordner"))?;
    std::fs::create_dir_all(dir)?;
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let result =
        std::fs::write(&temporary, content).and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/opt/nex panel/nexpanel";

    #[test]
    fn exec_quotes_the_path_and_adds_background() {
        assert_eq!(
            exec_command(EXE).unwrap(),
            "\"/opt/nex panel/nexpanel\" --background"
        );
    }

    #[test]
    fn exec_escapes_reserved_characters_on_both_levels() {
        assert_eq!(
            exec_command("/a\"b$c`d\\e%f").unwrap(),
            "\"/a\\\\\"b\\\\$c\\\\`d\\\\\\\\e%%f\" --background"
        );
    }

    #[test]
    fn exec_rejects_line_breaks() {
        assert!(exec_command("/a\nb").is_err());
        assert!(exec_command("/a\rb").is_err());
        assert!(desktop_entry("/a\nb").is_err());
    }

    #[test]
    fn written_entry_is_active_for_the_same_exe_only() {
        let entry = desktop_entry(EXE).unwrap();
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nType=Application\n"));
        assert!(entry.contains("\nTerminal=false\n"));
        assert!(
            entry.contains("\nIcon=nexpanel\n"),
            "icon of the installed hicolor theme"
        );
        assert!(entry_active(&entry, EXE));
        assert!(entry_active(&entry.replace('\n', "\r\n"), EXE));
        assert!(!entry_active(&entry, "/opt/old/nexpanel"));
        assert!(
            !entry_active(&entry, "/opt/nex panel/NexPanel"),
            "case matters"
        );
    }

    #[test]
    fn entry_with_other_command_is_not_active() {
        let quoted = exec_command(EXE).unwrap();
        for exec in [
            format!("Exec={EXE} --background"),
            format!("Exec={}", quoted.replace(" --background", "")),
            "Exec=".to_string(),
        ] {
            let content = format!("[Desktop Entry]\nType=Application\n{exec}\n");
            assert!(!entry_active(&content, EXE), "{exec}");
        }
        assert!(!entry_active("[Desktop Entry]\nType=Application\n", EXE));
        assert!(!entry_active("", EXE));
    }

    #[test]
    fn switched_off_entry_is_not_active() {
        let on = desktop_entry(EXE).unwrap();
        let hidden = format!("{on}Hidden=true\n");
        assert!(!entry_active(&hidden, EXE));
        assert!(entry_active(&format!("{on}Hidden=false\n"), EXE));
        let gnome = on.replace(
            "X-GNOME-Autostart-enabled=true",
            "X-GNOME-Autostart-enabled=false",
        );
        assert!(!entry_active(&gnome, EXE));
    }

    #[test]
    fn keys_outside_the_desktop_entry_group_and_comments_are_ignored() {
        let quoted = exec_command(EXE).unwrap();
        let other_group =
            format!("[Desktop Entry]\nType=Application\n[Desktop Action x]\nExec={quoted}\n");
        assert!(!entry_active(&other_group, EXE));
        let comment = format!("[Desktop Entry]\n# Exec={quoted}\nExec=/bin/true\n");
        assert!(!entry_active(&comment, EXE));
        let hidden_elsewhere = format!("[Desktop Entry]\nExec={quoted}\n[Other]\nHidden=true\n");
        assert!(entry_active(&hidden_elsewhere, EXE));
    }

    #[test]
    fn entry_path_lies_in_the_autostart_folder() {
        assert_eq!(
            entry_path(Path::new("/home/u/.config")),
            Path::new("/home/u/.config/autostart/nexpanel.desktop")
        );
    }

    #[test]
    fn write_read_and_remove_in_a_temporary_config_home() {
        let home = tempfile::tempdir().unwrap();
        let path = entry_path(home.path());
        assert!(!read_at(&path, EXE).unwrap(), "no file means off");
        write_at(&path, EXE, true).unwrap();
        assert!(read_at(&path, EXE).unwrap());
        assert!(!read_at(&path, "/other/nexpanel").unwrap());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            desktop_entry(EXE).unwrap()
        );
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, [FILE_NAME], "no temporary file remains");
        write_at(&path, EXE, false).unwrap();
        assert!(!path.exists());
        write_at(&path, EXE, false).unwrap();
    }

    #[test]
    fn rollback_restores_the_previous_file_or_its_absence() {
        let home = tempfile::tempdir().unwrap();
        let path = entry_path(home.path());

        // No file before: enabling and rolling back leaves none.
        let saved = saved_at(&path).unwrap();
        assert_eq!(saved, None);
        write_at(&path, EXE, true).unwrap();
        restore_at(&path, saved).unwrap();
        assert!(!path.exists());

        // User-edited file before: byte-for-byte back, even though it was not ours.
        let custom = "[Desktop Entry]\nExec=/bin/other\nHidden=true\n# mine\n".to_string();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &custom).unwrap();
        let saved = saved_at(&path).unwrap();
        assert_eq!(saved.as_deref(), Some(custom.as_str()));
        write_at(&path, EXE, true).unwrap();
        assert!(read_at(&path, EXE).unwrap());
        restore_at(&path, saved).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), custom);
        assert!(!read_at(&path, EXE).unwrap());
    }

    #[test]
    fn unreadable_path_is_an_error_not_off() {
        let home = tempfile::tempdir().unwrap();
        // A directory where the file should be: reading fails, it is not silently "off".
        let path = entry_path(home.path());
        std::fs::create_dir_all(&path).unwrap();
        assert!(read_at(&path, EXE).is_err());
    }
}
