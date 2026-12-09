//! App index of the Linux launcher: the `applications/` folders of the XDG data directories.
//!
//! `AppEntry::path` is the `.desktop` file; starting it is `search_window::launch`. Reading is
//! done by a background thread of [`LauncherProvider`](super::launcher::LauncherProvider)
//! through [`AppSource::scan`]; only directories passed in are read, so the tests use temporary
//! folders and never the real ones.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::{
    desktop_entry::{self, DesktopEntry, LaunchPlan},
    launcher::{AppEntry, AppSource},
};

/// Larger files are no application menu entries.
const MAX_FILE_BYTES: u64 = 256 * 1024;
/// Nesting below `applications/` that is followed (`applications/kde/foo.desktop`).
const MAX_DEPTH: usize = 6;

/// `applications` folders in priority order: the user's data home first, then the system data
/// directories. An entry of an earlier folder replaces one with the same file ID in a later one.
pub fn application_dirs(data_home: Option<PathBuf>, data_dirs: &[PathBuf]) -> Vec<PathBuf> {
    data_home
        .into_iter()
        .chain(data_dirs.iter().cloned())
        .map(|dir| dir.join("applications"))
        .collect()
}

/// Desktop file ID: the path below `applications/` with `/` replaced by `-`.
fn file_id(relative: &Path) -> String {
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("-")
}

/// Executable regular file (follows symlinks).
pub fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Reads `path` (a `.desktop` file of the index) and builds the command to start it. Never
/// starts anything. Fails for a file that is no longer there or no longer an application.
pub fn plan_from_file(path: &Path, locales: &[String]) -> Result<LaunchPlan, String> {
    if path.extension().is_none_or(|ext| ext != "desktop") {
        return Err(format!("{} ist kein .desktop-Eintrag", path.display()));
    }
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(format!("{} ist keine gültige Datei", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let entry = desktop_entry::parse(&String::from_utf8_lossy(&bytes), locales)
        .ok_or_else(|| format!("{} ist kein startbarer Anwendungseintrag", path.display()))?;
    let file = path
        .to_str()
        .ok_or_else(|| "Pfad ist kein gültiges UTF-8".to_string())?;
    desktop_entry::launch_plan(&entry, file).map_err(|e| e.to_string())
}

/// The process for `plan`: the program with each argument as its own value. No shell is
/// involved, so nothing in an argument can run as a command.
pub fn command(plan: &LaunchPlan) -> Command {
    let mut command = Command::new(&plan.argv[0]);
    command.args(&plan.argv[1..]);
    if let Some(dir) = &plan.working_dir {
        command.current_dir(dir);
    }
    command
}

pub struct DesktopEntrySource {
    dirs: Vec<PathBuf>,
    locales: Vec<String>,
    desktops: Vec<String>,
    /// Folders of `PATH`, for `TryExec` with a bare program name.
    path_dirs: Vec<PathBuf>,
    is_executable: fn(&Path) -> bool,
}

impl DesktopEntrySource {
    pub fn new(
        dirs: Vec<PathBuf>,
        locales: Vec<String>,
        desktops: Vec<String>,
        path_dirs: Vec<PathBuf>,
    ) -> Self {
        Self {
            dirs,
            locales,
            desktops,
            path_dirs,
            is_executable: is_executable_file,
        }
    }

    /// The folders, language, desktop and `PATH` of the current session.
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok();
        let data_home = crate::config::xdg_data_home(
            std::env::var_os("XDG_DATA_HOME"),
            std::env::var_os("HOME"),
        )
        .ok();
        let data_dirs = crate::config::xdg_data_dirs(std::env::var_os("XDG_DATA_DIRS"));
        Self::new(
            application_dirs(data_home, &data_dirs),
            desktop_entry::locales_from_env(var),
            desktop_entry::current_desktops(var("XDG_CURRENT_DESKTOP").as_deref()),
            std::env::var_os("PATH")
                .map(|path| std::env::split_paths(&path).collect())
                .unwrap_or_default(),
        )
    }

    /// Replaces the "is this file executable" test (tests have no real programs).
    #[cfg(test)]
    fn with_executable_check(mut self, check: fn(&Path) -> bool) -> Self {
        self.is_executable = check;
        self
    }

    fn program_exists(&self, program: &str) -> bool {
        if program.contains('/') {
            return (self.is_executable)(Path::new(program));
        }
        self.path_dirs
            .iter()
            .any(|dir| (self.is_executable)(&dir.join(program)))
    }

    /// An entry a menu would show and that can be started without a terminal.
    fn listed(&self, entry: &DesktopEntry) -> bool {
        entry.is_visible_on(&self.desktops)
            && !entry.terminal
            && entry.try_exec_ok(|program| self.program_exists(program))
    }

    fn walk(
        &self,
        root: &Path,
        dir: &Path,
        depth: usize,
        seen: &mut HashSet<String>,
        out: &mut Vec<AppEntry>,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = read.flatten().map(|entry| entry.path()).collect();
        // Same result on every run, whatever order the file system lists them in.
        paths.sort();
        for path in paths {
            // Flatpak and Nix export their entries as symlinks to files, so a file link is
            // followed (`metadata`); a link to a folder is not (no loops, no second copy).
            let Ok(link) = fs::symlink_metadata(&path) else {
                continue;
            };
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                if !link.file_type().is_symlink() {
                    self.walk(root, &path, depth + 1, seen, out);
                }
                continue;
            }
            let is_desktop = path.extension().is_some_and(|e| e == "desktop");
            if !meta.is_file() || !is_desktop || meta.len() > MAX_FILE_BYTES {
                continue;
            }
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let id = file_id(relative);
            if seen.contains(&id) {
                continue;
            }
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let Some(entry) = desktop_entry::parse(&String::from_utf8_lossy(&bytes), &self.locales)
            else {
                continue;
            };
            // Also a hidden or filtered entry hides the same ID of the folders after it.
            seen.insert(id);
            if self.listed(&entry) {
                out.push(AppEntry {
                    name: entry.name,
                    path,
                });
            }
        }
    }
}

impl AppSource for DesktopEntrySource {
    fn scan(&self) -> Vec<AppEntry> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for dir in &self.dirs {
            self.walk(dir, dir, 0, &mut seen, &mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, relative: &str, content: &str) {
        let path = dir.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn app(name: &str, extra: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec={name}\n{extra}\n")
    }

    fn source(dirs: &[&Path]) -> DesktopEntrySource {
        DesktopEntrySource::new(
            dirs.iter().map(|d| d.to_path_buf()).collect(),
            Vec::new(),
            vec!["GNOME".into()],
            Vec::new(),
        )
    }

    fn names(source: &DesktopEntrySource) -> Vec<String> {
        let mut names: Vec<String> = source.scan().into_iter().map(|e| e.name).collect();
        names.sort();
        names
    }

    #[test]
    fn application_dirs_put_the_user_first() {
        let dirs = application_dirs(
            Some(PathBuf::from("/home/u/.local/share")),
            &[
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ],
        );
        let expected: Vec<PathBuf> = [
            "/home/u/.local/share/applications",
            "/usr/local/share/applications",
            "/usr/share/applications",
        ]
        .map(PathBuf::from)
        .into();
        assert_eq!(dirs, expected);
        assert_eq!(application_dirs(None, &[]), Vec::<PathBuf>::new());
    }

    #[test]
    fn file_ids_join_folders_with_a_dash() {
        assert_eq!(file_id(Path::new("a.desktop")), "a.desktop");
        assert_eq!(
            file_id(Path::new("kde/org.kde.a.desktop")),
            "kde-org.kde.a.desktop"
        );
    }

    #[test]
    fn lists_desktop_files_with_name_and_path_and_ignores_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "one.desktop", &app("One", ""));
        write(dir.path(), "sub/two.desktop", &app("Two", ""));
        write(dir.path(), "notes.txt", &app("Text", ""));
        write(dir.path(), "broken.desktop", "not a desktop file");
        write(
            dir.path(),
            "link.desktop",
            "[Desktop Entry]\nType=Link\nName=L\nURL=x\n",
        );
        let source = source(&[dir.path()]);
        assert_eq!(names(&source), ["One", "Two"]);
        let one = source.scan().into_iter().find(|e| e.name == "One").unwrap();
        assert_eq!(one.path, dir.path().join("one.desktop"));
    }

    #[test]
    fn hides_nodisplay_hidden_terminal_and_other_desktops() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "shown.desktop", &app("Shown", ""));
        write(dir.path(), "a.desktop", &app("NoDisp", "NoDisplay=true"));
        write(dir.path(), "b.desktop", &app("Hid", "Hidden=true"));
        write(dir.path(), "c.desktop", &app("Term", "Terminal=true"));
        write(dir.path(), "d.desktop", &app("KdeOnly", "OnlyShowIn=KDE;"));
        write(
            dir.path(),
            "e.desktop",
            &app("NotGnome", "NotShowIn=GNOME;"),
        );
        write(
            dir.path(),
            "f.desktop",
            &app("GnomeOnly", "OnlyShowIn=GNOME;"),
        );
        assert_eq!(names(&source(&[dir.path()])), ["GnomeOnly", "Shown"]);
    }

    #[test]
    fn earlier_folders_win_and_a_hidden_entry_removes_the_system_one() {
        let user = tempfile::tempdir().unwrap();
        let system = tempfile::tempdir().unwrap();
        write(user.path(), "app.desktop", &app("Mine", ""));
        write(system.path(), "app.desktop", &app("System", ""));
        write(user.path(), "gone.desktop", &app("Gone", "Hidden=true"));
        write(system.path(), "gone.desktop", &app("StillThere", ""));
        write(system.path(), "other.desktop", &app("Other", ""));
        // The same file name in a subfolder is another ID.
        write(system.path(), "sub/app.desktop", &app("Nested", ""));
        assert_eq!(
            names(&source(&[user.path(), system.path()])),
            ["Mine", "Nested", "Other"]
        );
    }

    #[test]
    fn try_exec_checks_a_path_or_a_program_in_path() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.desktop", &app("Missing", "TryExec=nothere"));
        write(dir.path(), "b.desktop", &app("InPath", "TryExec=tool"));
        write(
            dir.path(),
            "c.desktop",
            &app("Absolute", "TryExec=/opt/x/run"),
        );
        write(
            dir.path(),
            "d.desktop",
            &app("AbsMissing", "TryExec=/opt/y/run"),
        );
        write(dir.path(), "e.desktop", &app("NoTry", ""));
        let bin = PathBuf::from("/fake/bin");
        let source = DesktopEntrySource::new(
            vec![dir.path().to_path_buf()],
            Vec::new(),
            Vec::new(),
            vec![PathBuf::from("/other"), bin],
        )
        .with_executable_check(|p| {
            p == Path::new("/fake/bin").join("tool") || p == Path::new("/opt/x/run")
        });
        assert_eq!(names(&source), ["Absolute", "InPath", "NoTry"]);
    }

    #[test]
    fn uses_the_localized_name() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "a.desktop",
            &app("Files", "Name[de]=Dateien\nName[fr]=Fichiers"),
        );
        let german = DesktopEntrySource::new(
            vec![dir.path().to_path_buf()],
            vec!["de_DE".into(), "de".into()],
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(names(&german), ["Dateien"]);
        assert_eq!(names(&source(&[dir.path()])), ["Files"]);
    }

    #[test]
    fn missing_folders_and_oversized_files_are_skipped_quietly() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "ok.desktop", &app("Ok", ""));
        let big = format!(
            "{}# {}\n",
            app("Big", ""),
            "x".repeat(MAX_FILE_BYTES as usize)
        );
        write(dir.path(), "big.desktop", &big);
        let missing = dir.path().join("does-not-exist");
        assert_eq!(names(&source(&[&missing, dir.path()])), ["Ok"]);
        assert!(source(&[]).scan().is_empty());
    }

    #[test]
    fn nesting_is_limited() {
        let dir = tempfile::tempdir().unwrap();
        let deep = "a/b/c/d/e/f/g/h";
        write(
            dir.path(),
            &format!("{deep}/deep.desktop"),
            &app("Deep", ""),
        );
        write(dir.path(), "a/b/near.desktop", &app("Near", ""));
        assert_eq!(names(&source(&[dir.path()])), ["Near"]);
    }

    #[cfg(unix)]
    #[test]
    fn follows_symlinked_entries_and_survives_loops() {
        let dir = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        write(store.path(), "real.desktop", &app("Linked", ""));
        std::os::unix::fs::symlink(
            store.path().join("real.desktop"),
            dir.path().join("link.desktop"),
        )
        .unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("loop")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("none"), dir.path().join("dead.desktop"))
            .unwrap();
        assert_eq!(names(&source(&[dir.path()])), ["Linked"]);
    }

    #[test]
    fn plan_from_file_builds_the_command_without_starting_anything() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "app.desktop",
            "[Desktop Entry]\nType=Application\nName=Demo\nName[de]=Beispiel\n\
             Exec=demo --title \"%c\" %U\nPath=/opt/demo\n",
        );
        let file = dir.path().join("app.desktop");
        let plan = plan_from_file(&file, &["de".to_string()]).unwrap();
        assert_eq!(plan.argv, ["demo", "--title", "Beispiel"]);
        assert_eq!(plan.working_dir.as_deref(), Some("/opt/demo"));
        let command = command(&plan);
        assert_eq!(command.get_program(), "demo");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--title", "Beispiel"]);
        assert_eq!(command.get_current_dir(), Some(Path::new("/opt/demo")));
    }

    #[test]
    fn plan_from_file_refuses_what_it_cannot_start() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "term.desktop", &app("Term", "Terminal=true"));
        write(dir.path(), "bad.desktop", "garbage");
        write(dir.path(), "x.txt", &app("Txt", ""));
        for name in ["term.desktop", "bad.desktop", "x.txt", "missing.desktop"] {
            assert!(
                plan_from_file(&dir.path().join(name), &[]).is_err(),
                "{name}"
            );
        }
        assert!(plan_from_file(dir.path(), &[]).is_err(), "a folder");
    }

    #[test]
    fn hostile_names_and_paths_stay_single_arguments() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "evil $(id) `x`;rm.desktop",
            "[Desktop Entry]\nType=Application\nName=a; reboot\nExec=app %c %k\n",
        );
        let file = dir.path().join("evil $(id) `x`;rm.desktop");
        let plan = plan_from_file(&file, &[]).unwrap();
        assert_eq!(plan.argv.len(), 3);
        assert_eq!(plan.argv[1], "a; reboot");
        assert_eq!(plan.argv[2], file.to_str().unwrap());
        let args: Vec<_> = command(&plan).get_args().map(|a| a.to_owned()).collect();
        assert_eq!(args.len(), 2);
    }
    #[test]
    fn from_env_does_not_panic_and_reads_nothing_by_itself() {
        // Building the source only collects folder names; scanning is the caller's decision.
        let source = DesktopEntrySource::from_env();
        assert!(!source.dirs.is_empty() || std::env::var_os("HOME").is_none());
    }
}
