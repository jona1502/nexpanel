//! Freedesktop `.desktop` files (Desktop Entry Specification) for the Linux app launcher.
//!
//! Pure and `std`-only: parsing, the show/hide rules and the `Exec` handling work on strings, so
//! they are tested on every host with fixture text. Nothing here reads the file system, starts a
//! process or looks at the environment; callers pass locales, desktops and paths in.
//!
//! `Exec` is never given to a shell. [`launch_plan`] splits it into an argument vector itself
//! (double quotes with backslash escapes, as the spec describes; single quotes and a backslash
//! outside quotes are accepted too, as GLib does, because many real files use them) and replaces
//! the field codes afterwards, so a value that ends up in an argument (`%c`, `%k`, `%i`) can
//! never be re-read as syntax. No variable, glob or command substitution happens anywhere.

use std::collections::HashMap;

/// The parts of a `[Desktop Entry]` group that the launcher needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopEntry {
    /// `Name`, in the first matching language of the requested locales.
    pub name: String,
    /// `Exec` with the file-level escapes (`\s`, `\\`, ...) already resolved; field codes and
    /// quotes are still in it.
    pub exec: String,
    pub try_exec: Option<String>,
    /// `Icon` (a theme name or an absolute path); only used for `%i`.
    pub icon: Option<String>,
    /// `Path`: working directory of the program.
    pub path: Option<String>,
    /// `Terminal=true`: the program needs a terminal window.
    pub terminal: bool,
    pub no_display: bool,
    pub hidden: bool,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
}

/// Resolves `\s`, `\n`, `\t`, `\r` and `\\` of a value; any other backslash stays.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Splits a `;` separated value list; `\;` is a literal semicolon. Empty items are dropped.
fn split_list(value: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&';') => {
                current.push(';');
                chars.next();
            }
            ';' => items.push(std::mem::take(&mut current)),
            c => current.push(c),
        }
    }
    items.push(current);
    items
        .into_iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// Locale names to try for localized keys, most specific first: `de_DE.UTF-8@euro` gives
/// `de_DE@euro`, `de_DE`, `de@euro`, `de`. The encoding is dropped. `C`, `POSIX` and an empty
/// value give nothing.
pub fn locale_candidates(locale: &str) -> Vec<String> {
    let locale = locale.trim();
    if locale.is_empty() || locale == "C" || locale == "POSIX" {
        return Vec::new();
    }
    let (rest, modifier) = match locale.split_once('@') {
        Some((rest, modifier)) => (rest, Some(modifier)),
        None => (locale, None),
    };
    let rest = rest.split_once('.').map_or(rest, |(before, _)| before);
    let (lang, country) = match rest.split_once('_') {
        Some((lang, country)) => (lang, Some(country)),
        None => (rest, None),
    };
    if lang.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(country) = country.filter(|c| !c.is_empty()) {
        if let Some(modifier) = modifier {
            out.push(format!("{lang}_{country}@{modifier}"));
        }
        out.push(format!("{lang}_{country}"));
    }
    if let Some(modifier) = modifier {
        out.push(format!("{lang}@{modifier}"));
    }
    out.push(lang.to_string());
    out
}

/// Locale names to try, from the usual variables: `LANGUAGE` (a `:` list, first), then the
/// first non-empty of `LC_ALL`, `LC_MESSAGES`, `LANG`. Under `C`/`POSIX` nothing is localized,
/// as `LANGUAGE` is ignored there too.
pub fn locales_from_env(get: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let main = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(&get)
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    if main.is_empty() || main == "C" || main == "POSIX" {
        return Vec::new();
    }
    let mut out = Vec::new();
    for locale in get("LANGUAGE")
        .unwrap_or_default()
        .split(':')
        .chain(std::iter::once(main.as_str()))
    {
        for candidate in locale_candidates(locale) {
            if !out.contains(&candidate) {
                out.push(candidate);
            }
        }
    }
    out
}

/// Parses the `[Desktop Entry]` group of `content`. Returns `None` for anything that is not a
/// launchable application: another `Type`, no `Name`, no `Exec` (for example an entry that is
/// only D-Bus activatable). `locales` come from [`locales_from_env`].
pub fn parse(content: &str, locales: &[String]) -> Option<DesktopEntry> {
    let mut in_group = false;
    let mut seen_group = false;
    let mut values: HashMap<&str, String> = HashMap::new();
    let mut names: HashMap<&str, String> = HashMap::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(group) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if seen_group {
                break;
            }
            in_group = group == "Desktop Entry";
            seen_group = in_group;
            continue;
        }
        if !in_group {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), unescape(value.trim_start()));
        match key.strip_prefix("Name[").and_then(|k| k.strip_suffix(']')) {
            Some(locale) => {
                names.entry(locale).or_insert(value);
            }
            // The first occurrence wins.
            None => {
                values.entry(key).or_insert(value);
            }
        }
    }
    if values.get("Type").map(String::as_str) != Some("Application") {
        return None;
    }
    let name = locales
        .iter()
        .find_map(|locale| names.get(locale.as_str()))
        .or_else(|| values.get("Name"))
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())?;
    let exec = values
        .get("Exec")
        .map(|exec| exec.trim().to_string())
        .filter(|exec| !exec.is_empty())?;
    let text = |key: &str| {
        values
            .get(key)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    let flag = |key: &str| values.get(key).is_some_and(|value| value == "true");
    let list = |key: &str| values.get(key).map(|v| split_list(v)).unwrap_or_default();
    Some(DesktopEntry {
        name,
        exec,
        try_exec: text("TryExec"),
        icon: text("Icon"),
        path: text("Path"),
        terminal: flag("Terminal"),
        no_display: flag("NoDisplay"),
        hidden: flag("Hidden"),
        only_show_in: list("OnlyShowIn"),
        not_show_in: list("NotShowIn"),
    })
}

/// Names of the running desktop from `XDG_CURRENT_DESKTOP` (`ubuntu:GNOME` gives two).
pub fn current_desktops(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(':')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

impl DesktopEntry {
    /// Whether a menu would list this entry on `desktops`: not `Hidden`, not `NoDisplay`, and
    /// the `OnlyShowIn`/`NotShowIn` lists allow the running desktop.
    pub fn is_visible_on(&self, desktops: &[String]) -> bool {
        if self.hidden || self.no_display {
            return false;
        }
        let listed = |list: &[String]| desktops.iter().any(|d| list.contains(d));
        if !self.only_show_in.is_empty() && !listed(&self.only_show_in) {
            return false;
        }
        !listed(&self.not_show_in)
    }

    /// False if `TryExec` names a program that `is_executable` does not know. `TryExec` is a
    /// program name (looked up in `PATH`) or an absolute path; the lookup is the caller's.
    pub fn try_exec_ok(&self, is_executable: impl Fn(&str) -> bool) -> bool {
        self.try_exec.as_deref().is_none_or(is_executable)
    }
}

/// Why an `Exec` line cannot be turned into a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecError {
    /// A quote that is never closed.
    Unbalanced,
    /// Nothing left to start.
    Empty,
    /// `%x` that the specification does not define (or a `%` at the end).
    UnknownFieldCode(char),
    /// `Terminal=true`: there is no terminal to run it in.
    NeedsTerminal,
}

impl std::fmt::Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unbalanced => write!(f, "Exec: Anführungszeichen nicht geschlossen"),
            Self::Empty => write!(f, "Exec ist leer"),
            Self::UnknownFieldCode(c) => write!(f, "Exec: unbekannter Platzhalter %{c}"),
            Self::NeedsTerminal => write!(f, "Der Eintrag benötigt ein Terminal"),
        }
    }
}

/// Splits `exec` into arguments. Whitespace separates; `"..."` groups (inside it `\"`, `` \` ``,
/// `\$` and `\\` give the plain character, any other backslash stays); `'...'` is literal; a
/// backslash outside quotes takes the next character literally. Nothing is expanded.
pub fn split_exec(exec: &str) -> Result<Vec<String>, ExecError> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' => {
                if in_token {
                    args.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            '"' => {
                in_token = true;
                loop {
                    match chars.next().ok_or(ExecError::Unbalanced)? {
                        '"' => break,
                        '\\' => match chars.next().ok_or(ExecError::Unbalanced)? {
                            escaped @ ('"' | '`' | '$' | '\\') => current.push(escaped),
                            other => {
                                current.push('\\');
                                current.push(other);
                            }
                        },
                        other => current.push(other),
                    }
                }
            }
            '\'' => {
                in_token = true;
                loop {
                    match chars.next().ok_or(ExecError::Unbalanced)? {
                        '\'' => break,
                        other => current.push(other),
                    }
                }
            }
            '\\' => {
                in_token = true;
                current.push(chars.next().unwrap_or('\\'));
            }
            other => {
                in_token = true;
                current.push(other);
            }
        }
    }
    if in_token {
        args.push(current);
    }
    Ok(args)
}

/// The command a `.desktop` file starts: program plus arguments and the working directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchPlan {
    /// `argv[0]` is the program (looked up in `PATH` unless it contains a `/`).
    pub argv: Vec<String>,
    pub working_dir: Option<String>,
}

/// Builds the command for `entry`, loaded from `desktop_file` (for `%k`). No files or URLs are
/// passed, so `%f %F %u %U` and the deprecated `%d %D %n %N %v %m` vanish (an argument that
/// consisted only of such a code is dropped); `%i` becomes `--icon <Icon>` (nothing without an
/// icon), `%c` the name, `%k` the path of the file, `%%` a percent sign.
pub fn launch_plan(entry: &DesktopEntry, desktop_file: &str) -> Result<LaunchPlan, ExecError> {
    if entry.terminal {
        return Err(ExecError::NeedsTerminal);
    }
    let mut argv = Vec::new();
    for token in split_exec(&entry.exec)? {
        if token == "%i" {
            if let Some(icon) = &entry.icon {
                argv.push("--icon".to_string());
                argv.push(icon.clone());
            }
            continue;
        }
        let mut arg = String::new();
        let mut removed_code = false;
        let mut chars = token.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                arg.push(c);
                continue;
            }
            match chars.next() {
                Some('%') => arg.push('%'),
                Some('c') => arg.push_str(&entry.name),
                Some('k') => arg.push_str(desktop_file),
                Some('f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' | 'i') => {
                    removed_code = true;
                }
                Some(other) => return Err(ExecError::UnknownFieldCode(other)),
                None => return Err(ExecError::UnknownFieldCode('%')),
            }
        }
        if !(removed_code && arg.is_empty()) {
            argv.push(arg);
        }
    }
    if argv.first().is_none_or(|program| program.is_empty()) {
        return Err(ExecError::Empty);
    }
    Ok(LaunchPlan {
        argv,
        working_dir: entry.path.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn de() -> Vec<String> {
        locales_from_env(|name| (name == "LANG").then(|| "de_DE.UTF-8".to_string()))
    }

    const FIREFOX: &str = "\
# comment
[Desktop Entry]
Version=1.0
Type=Application
Name=Firefox Web Browser
Name[de]=Firefox Webbrowser
Name[de_AT]=Firefox Browser (AT)
Name[fr]=Navigateur Firefox
Comment=Browse the Web
Exec=firefox %u
Icon=firefox
Terminal=false
Categories=Network;WebBrowser;

[Desktop Action new-window]
Name=New Window
Exec=firefox --new-window %u
";

    fn entry(exec: &str) -> DesktopEntry {
        parse(
            &format!("[Desktop Entry]\nType=Application\nName=Demo\nExec={exec}\n"),
            &[],
        )
        .expect("valid entry")
    }

    fn argv(exec: &str) -> Vec<String> {
        launch_plan(&entry(exec), "/usr/share/applications/demo.desktop")
            .unwrap()
            .argv
    }

    #[test]
    fn parses_the_main_group_only() {
        let e = parse(FIREFOX, &[]).unwrap();
        assert_eq!(e.name, "Firefox Web Browser");
        assert_eq!(e.exec, "firefox %u", "action groups are ignored");
        assert_eq!(e.icon.as_deref(), Some("firefox"));
        assert!(!e.terminal && !e.no_display && !e.hidden);
    }

    #[test]
    fn picks_the_localized_name_most_specific_first() {
        assert_eq!(parse(FIREFOX, &de()).unwrap().name, "Firefox Webbrowser");
        let at = locales_from_env(|n| (n == "LC_ALL").then(|| "de_AT.UTF-8".to_string()));
        assert_eq!(parse(FIREFOX, &at).unwrap().name, "Firefox Browser (AT)");
        let it = locales_from_env(|n| (n == "LANG").then(|| "it_IT.UTF-8".to_string()));
        assert_eq!(parse(FIREFOX, &it).unwrap().name, "Firefox Web Browser");
    }

    #[test]
    fn locale_candidates_follow_the_spec_order() {
        assert_eq!(
            locale_candidates("sr_YU.UTF-8@Latn"),
            ["sr_YU@Latn", "sr_YU", "sr@Latn", "sr"]
        );
        assert_eq!(locale_candidates("de_DE.UTF-8"), ["de_DE", "de"]);
        assert_eq!(locale_candidates("de"), ["de"]);
        for none in ["", "C", "POSIX", " ", "_DE"] {
            assert!(locale_candidates(none).is_empty(), "{none:?}");
        }
    }

    #[test]
    fn locales_from_env_uses_language_then_the_first_set_variable() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            locales_from_env(move |name| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v.to_string())
            })
        };
        assert_eq!(
            env(&[("LANGUAGE", "fr:de"), ("LANG", "de_DE.UTF-8")]),
            ["fr", "de", "de_DE"]
        );
        // LC_ALL beats LC_MESSAGES beats LANG; an empty one is skipped.
        assert_eq!(
            env(&[("LC_ALL", ""), ("LC_MESSAGES", "en_US"), ("LANG", "de")]),
            ["en_US", "en"]
        );
        assert!(env(&[("LANG", "C"), ("LANGUAGE", "de")]).is_empty());
        assert!(env(&[]).is_empty());
    }

    #[test]
    fn rejects_what_is_not_a_launchable_application() {
        for content in [
            "[Desktop Entry]\nType=Link\nName=x\nURL=http://x\n",
            "[Desktop Entry]\nType=Directory\nName=x\n",
            "[Desktop Entry]\nName=x\nExec=x\n",
            "[Desktop Entry]\nType=Application\nExec=x\n",
            "[Desktop Entry]\nType=Application\nName=  \nExec=x\n",
            "[Desktop Entry]\nType=Application\nName=x\n",
            "[Desktop Entry]\nType=Application\nName=x\nExec=\n",
            "[Desktop Entry]\nType=Application\nName=x\nDBusActivatable=true\n",
            "[Other]\nType=Application\nName=x\nExec=x\n",
            "Type=Application\nName=x\nExec=x\n",
            "",
        ] {
            assert_eq!(parse(content, &[]), None, "{content:?}");
        }
    }

    #[test]
    fn reads_flags_lists_and_optional_keys() {
        let e = parse(
            "[Desktop Entry]\nType=Application\nName=x\nExec=x\nNoDisplay=true\nHidden=true\n\
             Terminal=true\nTryExec=/usr/bin/x\nPath=/opt/x\nOnlyShowIn=GNOME;KDE;\n\
             NotShowIn=Unity\\;X;XFCE\n",
            &[],
        )
        .unwrap();
        assert!(e.no_display && e.hidden && e.terminal);
        assert_eq!(e.try_exec.as_deref(), Some("/usr/bin/x"));
        assert_eq!(e.path.as_deref(), Some("/opt/x"));
        assert_eq!(e.only_show_in, ["GNOME", "KDE"]);
        assert_eq!(e.not_show_in, ["Unity;X", "XFCE"], "escaped semicolon");
        // Anything but a literal `true` is false.
        let e = parse(
            "[Desktop Entry]\nType=Application\nName=x\nExec=x\nNoDisplay=yes\nHidden=1\n",
            &[],
        )
        .unwrap();
        assert!(!e.no_display && !e.hidden);
    }

    #[test]
    fn first_occurrence_wins_and_spaces_around_equals_are_ignored() {
        let e = parse(
            "[Desktop Entry]\nType = Application\nName = First\nName=Second\nExec = x --a\n",
            &[],
        )
        .unwrap();
        assert_eq!(e.name, "First");
        assert_eq!(e.exec, "x --a");
    }

    #[test]
    fn value_escapes_are_resolved_once() {
        let e = parse(
            "[Desktop Entry]\nType=Application\nName=a\\sb\nExec=x\\\\y \\q\n",
            &[],
        )
        .unwrap();
        assert_eq!(e.name, "a b");
        assert_eq!(e.exec, "x\\y \\q", "unknown escapes keep the backslash");
    }

    #[test]
    fn visibility_follows_hidden_nodisplay_and_desktop_lists() {
        let gnome = current_desktops(Some("ubuntu:GNOME"));
        assert_eq!(gnome, ["ubuntu", "GNOME"]);
        let with = |extra: &str| {
            parse(
                &format!("[Desktop Entry]\nType=Application\nName=x\nExec=x\n{extra}\n"),
                &[],
            )
            .unwrap()
        };
        assert!(with("").is_visible_on(&gnome));
        assert!(with("").is_visible_on(&[]));
        assert!(!with("NoDisplay=true").is_visible_on(&gnome));
        assert!(!with("Hidden=true").is_visible_on(&gnome));
        assert!(with("OnlyShowIn=GNOME;").is_visible_on(&gnome));
        assert!(!with("OnlyShowIn=KDE;").is_visible_on(&gnome));
        assert!(
            !with("OnlyShowIn=GNOME;").is_visible_on(&[]),
            "unknown desktop"
        );
        assert!(!with("NotShowIn=GNOME;").is_visible_on(&gnome));
        assert!(with("NotShowIn=KDE;").is_visible_on(&gnome));
        assert!(with("NotShowIn=KDE;").is_visible_on(&[]));
        assert_eq!(current_desktops(None), Vec::<String>::new());
        assert_eq!(current_desktops(Some(":KDE:")), ["KDE"]);
    }

    #[test]
    fn try_exec_decides_through_the_callback() {
        let e = parse(
            "[Desktop Entry]\nType=Application\nName=x\nExec=x\nTryExec=missing\n",
            &[],
        )
        .unwrap();
        assert!(!e.try_exec_ok(|_| false));
        assert!(e.try_exec_ok(|program| program == "missing"));
        let plain = entry("x");
        assert!(plain.try_exec_ok(|_| false), "no TryExec, nothing to check");
    }

    #[test]
    fn splits_plain_quoted_and_escaped_arguments() {
        let split = |s| split_exec(s).unwrap();
        assert_eq!(split("a b   c"), ["a", "b", "c"]);
        assert_eq!(split("  a\tb "), ["a", "b"]);
        assert_eq!(split(r#""a b" c"#), ["a b", "c"]);
        assert_eq!(split(r#""a \"q\" \$x \`y\` \\""#), [r#"a "q" $x `y` \"#]);
        assert_eq!(split(r#""a\nb""#), [r"a\nb"], "other backslashes stay");
        assert_eq!(
            split("sh -c 'echo \"hi\" $HOME'"),
            ["sh", "-c", "echo \"hi\" $HOME"]
        );
        assert_eq!(split(r"a\ b"), ["a b"]);
        assert_eq!(split(r#"a "" b"#), ["a", "", "b"], "empty quoted argument");
        assert_eq!(split(r#"pre"fix post"fix"#), ["prefix postfix"]);
        assert_eq!(split(""), Vec::<String>::new());
        assert_eq!(split("a\\"), ["a\\"]);
        assert_eq!(split_exec("\"open"), Err(ExecError::Unbalanced));
        assert_eq!(split_exec("'open"), Err(ExecError::Unbalanced));
        assert_eq!(split_exec("\"a\\"), Err(ExecError::Unbalanced));
    }

    #[test]
    fn shell_syntax_is_data_not_syntax() {
        // Nothing is expanded or executed; the characters arrive as plain arguments.
        assert_eq!(
            argv("app $(reboot) `id` ; rm -rf ~ && x | y > z *"),
            [
                "app",
                "$(reboot)",
                "`id`",
                ";",
                "rm",
                "-rf",
                "~",
                "&&",
                "x",
                "|",
                "y",
                ">",
                "z",
                "*"
            ]
        );
        assert_eq!(argv(r#"app "$HOME/a b""#), ["app", "$HOME/a b"]);
    }

    #[test]
    fn field_codes_without_files_vanish() {
        assert_eq!(argv("firefox %u"), ["firefox"]);
        assert_eq!(argv("gimp-2.10 %U %F %f"), ["gimp-2.10"]);
        for code in ["d", "D", "n", "N", "v", "m"] {
            assert_eq!(argv(&format!("app %{code} x")), ["app", "x"], "%{code}");
        }
        assert_eq!(argv("app --file=%f"), ["app", "--file="], "embedded code");
        assert_eq!(argv(r#"app "%u" y"#), ["app", "y"], "quoted, still dropped");
    }

    #[test]
    fn expands_name_file_icon_and_percent() {
        let file = "/usr/share/applications/demo.desktop";
        let plan = |entry: &DesktopEntry| launch_plan(entry, file).unwrap().argv;
        let mut e = entry("app %c %k 100%% --t=%c");
        assert_eq!(
            plan(&e),
            ["app", "Demo", file, "100%", "--t=Demo"],
            "name and path are single arguments"
        );
        e.exec = "app %i x".into();
        assert_eq!(plan(&e), ["app", "x"], "no icon, nothing");
        e.icon = Some("my icon".into());
        assert_eq!(plan(&e), ["app", "--icon", "my icon", "x"]);
    }

    #[test]
    fn expanded_values_are_never_split_or_reparsed() {
        let mut e = entry("app %c");
        e.name = r#"x" ; "rm -rf ~"#.into();
        assert_eq!(
            launch_plan(&e, "/a b/\"c\".desktop").unwrap().argv,
            ["app", r#"x" ; "rm -rf ~"#]
        );
        let mut e = entry("app %k");
        e.name = "n".into();
        assert_eq!(
            launch_plan(&e, "/tmp/$(id) `x`.desktop").unwrap().argv,
            ["app", "/tmp/$(id) `x`.desktop"]
        );
    }

    #[test]
    fn bad_exec_lines_are_errors_not_guesses() {
        let plan = |exec: &str| {
            let mut e = entry("x");
            e.exec = exec.into();
            launch_plan(&e, "f.desktop")
        };
        assert_eq!(plan("app %z"), Err(ExecError::UnknownFieldCode('z')));
        assert_eq!(plan("app 100%"), Err(ExecError::UnknownFieldCode('%')));
        assert_eq!(plan("app \"x"), Err(ExecError::Unbalanced));
        assert_eq!(plan("%u"), Err(ExecError::Empty));
        assert_eq!(plan("   "), Err(ExecError::Empty));
        assert_eq!(plan("\"\" a"), Err(ExecError::Empty), "empty program");
        let mut terminal = entry("htop");
        terminal.terminal = true;
        assert_eq!(
            launch_plan(&terminal, "f.desktop"),
            Err(ExecError::NeedsTerminal)
        );
        assert!(ExecError::NeedsTerminal.to_string().contains("Terminal"));
    }

    #[test]
    fn working_directory_comes_from_path() {
        let e = parse(
            "[Desktop Entry]\nType=Application\nName=x\nExec=x\nPath=/opt/x\n",
            &[],
        )
        .unwrap();
        assert_eq!(
            launch_plan(&e, "f").unwrap().working_dir.as_deref(),
            Some("/opt/x")
        );
        assert_eq!(launch_plan(&entry("x"), "f").unwrap().working_dir, None);
    }

    #[test]
    fn the_autostart_file_of_this_app_round_trips_for_odd_paths() {
        use crate::platform::xdg_autostart::{desktop_entry, exec_command};
        for exe in [
            "/usr/bin/nexpanel",
            "/tmp/a b/\"x\"/nexpanel",
            "/tmp/$HOME/`id`/100%/back\\slash/nexpanel",
        ] {
            let file = desktop_entry(exe).unwrap();
            assert!(file.contains(&exec_command(exe).unwrap()));
            let e = parse(&file, &[]).expect("own autostart file parses");
            let plan = launch_plan(&e, "nexpanel.desktop").unwrap();
            assert_eq!(plan.argv, [exe, "--background"], "{exe}");
        }
    }
}
