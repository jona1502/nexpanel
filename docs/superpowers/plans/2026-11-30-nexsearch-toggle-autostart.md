# NexSearch-Schalter und Autostart-Hinweis Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** NexSearch lässt sich in den Einstellungen aus- und einschalten (Teil 1), und ein verlorener Autostart-Eintrag wird als Hinweis mit Aktionen angezeigt, ohne dass der gespeicherte Wunsch unbemerkt überschrieben wird (Teil 2).

**Architecture:** Teil 1 trennt die Entscheidung „registrieren, freigeben, nichts tun, Tray-Meldung erlaubt“ in eine reine Funktion (`hotkey_sync`), die `main.rs` nur noch ausführt. Teil 2 lässt den Einstellungs-Worker drei Werte getrennt führen (gespeicherter Wunsch, bekannter Windows-Zustand, Wert der UI). Registry-Zugriffe liegen hinter dem Trait `AutostartPort`; Autostart ändert nur noch ein eigener Befehl, `Save` ignoriert das Feld `autostart`.

**Tech Stack:** Rust 1.96.1 (Edition 2024), Slint 1.18.1, `winreg` (unverändert), Cargo-Workspace mit Paket `nexpanel` (Lib und Binary).

**Spec:** `docs/superpowers/specs/2026-11-30-nexsearch-toggle-autostart-design.md` (verbindlich). Alle Zeilenangaben dieses Plans beziehen sich auf `main` bei `97b0cd0` und wurden im Code geprüft. Es wurde nichts gebaut oder getestet.

## Global Constraints

- „Keine neuen Abhängigkeiten. Neue UI-Texte sind wie bisher deutsch.“ Keine Versionsänderung (`Cargo.toml` bleibt 0.2.2).
- „Automatische Tests ändern weder echte Einstellungen noch die echte Registry. Solange der Defender-Vorfall offen ist, werden App und Setup auf dem PC des Nutzers nicht gestartet. Tests von Hand gelten bis dahin als nicht ausgeführt.“ Die Autostart-Handtests brauchen zusätzlich die Zustimmung des Nutzers.
- „Teil 1 und Teil 2 werden getrennt umgesetzt und committet.“ Teil 1 = Task 1 und 2, Teil 2 = Task 3 bis 5.
- „Darf nicht passieren: NexPanel legt einen fehlenden Autostart-Eintrag ohne Klick des Nutzers wieder an oder umgeht Sicherheitssoftware.“ Registry schreiben darf nur der Befehl `SetAutostart` (Checkbox, Tray, NexSearch, „Wieder aktivieren“), nie beim Laden, `Save`, `Reset` oder `DismissAutostartNotice`.
- Kein Release-Build, kein Paket, kein Start der App, kein Setup, kein Push, kein PR, kein Merge. Nur `cargo fmt`, `check`, `clippy`, `test` (mit `-j 2`, BelowNormal).
- Commit-Nachrichten: Conventional Commits, nach einer Leerzeile die Zeile `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Bestehende Kommentare in angefassten Dateien bleiben erhalten.

## Arbeitsumgebung (gilt für alle Tasks)

Worktree `D:\Dev\privat\nexpanel-nexsearch-toggle`, Branch `feat/nexsearch-toggle-autostart-hint` von `main`, Target-Verzeichnis `D:\Dev\privat\nexpanel-nexsearch-toggle-target`. Alle Befehle laufen in PowerShell im Worktree-Wurzelverzeichnis. Der Zustand der Shell bleibt zwischen Aufrufen nicht erhalten: Die Funktion unten vor jedem neuen Shell-Aufruf mitschicken. Sie setzt das Target-Verzeichnis und senkt die Priorität der Shell selbst auf BelowNormal; `cargo` und `rustc` erben sie (kein `cmd /c start` nötig). `'--'` bleibt in Anführungszeichen, damit PowerShell es unverändert an Cargo gibt.

```powershell
function Invoke-NexCargo {
    $env:CARGO_TARGET_DIR = 'D:\Dev\privat\nexpanel-nexsearch-toggle-target'
    (Get-Process -Id $PID).PriorityClass = 'BelowNormal'
    & cargo @args
}
```

Abkürzungen: **LIB** = `Invoke-NexCargo test -j 2 --locked -p nexpanel --lib`, **BIN** = `Invoke-NexCargo test -j 2 --locked -p nexpanel --bin nexpanel`. Erwartetes Ergebnis jedes grünen Laufs: Zeile `test result: ok.` mit `0 failed` und die genannten Testnamen in der Liste. Die Test-Executables enthalten kein `main` der App.

## Review Focus

Von den Tests der Tasks nicht schon durch die Spec-Liste abgedeckt, am ehesten fehleranfällig:

1. Snapshot eines älteren Speicherns trifft nach einem neueren Klick ein: darf weder die UI noch das Kürzel zurückstellen (sonst würde das nächste Speichern den alten Wert übernehmen) und keine Tray-Meldung auslösen (Task 1: `snapshot_is_current_only_when_nothing_newer_is_outstanding`; dass `main.rs` veraltete Snapshots überspringt, ist nur durch Code-Review und Handtest S27 prüfbar).
2. `Save` mit veraltetem `autostart`-Wert, vor oder nach „Wieder aktivieren“ / „Nicht mehr anzeigen“ abgeschickt: darf weder den Klick rückgängig machen noch als Umschalten zählen, in beiden Reihenfolgen (Task 4: `stale_save_*`, `dismiss_and_stale_save_in_both_orders`).
3. Registry beim Laden nicht lesbar: der gespeicherte Wunsch geht beim nächsten Speichern nicht verloren (Task 4: `unreadable_registry_at_load_keeps_the_wish`).
4. Unlesbare Einstellungsdatei: keine Aktion darf die Registry ändern, Zurücksetzen übernimmt den Windows-Zustand als Wunsch (Task 4: `blocked_file_stops_every_registry_action`, `reset_of_unreadable_file_adopts_windows_state`).
5. Fehler beim Anlegen des Hotkey-Fensters: bei „Aus“ nur Log, bei „Ein“ Hinweis nach dem Laden und nach erneutem Einschalten, nie eine Tray-Meldung (Task 1: `missing_hotkey_window_warns_only_while_enabled`).

---

## Dateiübersicht

| Datei | Verantwortung | Task |
|---|---|---|
| `apps/desktop/src/config.rs` | Feld `search_enabled` | 1 |
| `apps/desktop/src/hotkey_sync.rs` (neu) | reine Entscheidung und Ausführung gegen `HotkeyManager` | 1 |
| `apps/desktop/src/settings_worker.rs` | `Outstanding` (1), Umbau auf Port und neue Befehle (4) | 1, 4 |
| `apps/desktop/src/lib.rs` | `pub mod hotkey_sync;` (1), `pub mod autostart;` (3) | 1, 3 |
| `apps/desktop/src/main.rs`, `apps/desktop/ui/main.slint` | Verdrahtung | 1, 2, 4 (nur Zeile 457), 5 |
| `apps/desktop/src/search_controller.rs` | `SearchController::close` | 2 |
| `apps/desktop/src/platform.rs` | `AutostartState`, `classify_autostart`, `read_autostart_state` | 3, 4 |
| `apps/desktop/src/autostart.rs` (neu) | `Notice`, `AutostartPort`, `SystemAutostart`, `FakePort` (nur Tests) | 3 |
| `docs/testing.md` | Handtests NexSearch-Schalter (2), M9 (5) | 2, 5 |

`nexsearch/commands.rs`, `tray.rs`, `hotkey.rs` bleiben unverändert (geprüft: `ToggleAutostart` wird in `main.rs:651-656` ausgeführt, `HotkeyManager::unregister` und `set_hotkey` genügen, `hotkey.rs:194-261`).

---

### Task 1: Einstellung `search_enabled`, Hotkey-Entscheidung, Veraltungszähler (Teil 1, Logik)

**Files:**
- Modify: `apps/desktop/src/config.rs:163-166` (neue Hilfsfunktion neben `lenient_u64`), `:179-208` (Struct), `:209-225` (`Default`), Tests als neues `mod switch_tests` am Dateiende (nach `:574`)
- Create: `apps/desktop/src/hotkey_sync.rs`
- Modify: `apps/desktop/src/lib.rs:4` (`pub mod hotkey_sync;` nach `pub mod hotkey;`)
- Modify: `apps/desktop/src/settings_worker.rs` (nach `Snapshot`, `:11-15`, und ein eigenes Testmodul am Dateiende nach `:209`)
- Modify: `apps/desktop/ui/main.slint:102` (Property), `apps/desktop/src/main.rs:315-330` (`config_from`) und `:346-363` (`apply_config`), damit das Workspace kompiliert und ein Speichern anderer Einstellungen das Feld erhält
- Docs: `docs/superpowers/specs/…-design.md` und dieser Plan als erster Commit

**Interfaces:**
- Consumes: `config::SearchHotkey` (Copy, Eq; `hotkey() -> Hotkey`, `config.rs:96-120`); `hotkey::{HotkeyManager<B>, HotkeyBackend, HotkeyStatus}` (`set_hotkey(Hotkey) -> HotkeyStatus`, `unregister()`, `message() -> String`, `fallback()`; `hotkey.rs:145-261`).
- Produces:
  - `Config.search_enabled: bool` (Default `true`; jeder JSON-Wert außer `true`/`false` wird `true`).
  - `hotkey_sync::Applied { Unset, Off, On(SearchHotkey) }` (Default `Unset`), `Want { enabled: bool, hotkey: SearchHotkey }`, `Action { Nothing, Release, Register { balloon: bool } }`, `pub fn decide(applied: Applied, want: Want) -> (Action, Applied)`.
  - `SyncEffect { status: String, warning: bool, balloon: Option<String>, released: bool }`.
  - `HotkeyControl` (`Default`): `pub fn sync<B: HotkeyBackend>(&mut self, manager: Option<&mut HotkeyManager<B>>, window_error: Option<HotkeyStatus>, want: Want) -> Option<SyncEffect>`, `pub fn accepts_hotkey(&self) -> bool` (true nur bei `On(_)`).
  - `settings_worker::Outstanding` (`Default`): `pub fn sent(&self)`, `pub fn arrived(&self, count: usize) -> bool` (true = der neueste der eingetroffenen Snapshots ist aktuell).

**Entscheidungen (verbindlich):**
- `decide`: Ziel „aus“: `applied == Off` → `Nothing`, sonst `Release` und `Off`. Ziel „an“: `On(gleiches Kürzel)` → `Nothing`; `Unset` → `Register{balloon: true}`; `Off` → `Register{balloon: false}` (Einschalten meldet nie, auch nicht nach fehlgeschlagenem Speichern); `On(anderes Kürzel)` → `Register{balloon: true}`. Das Kürzel zählt nur im Zustand „an“. Ein Kürzelwechsel bei „aus“ ändert nichts und wird beim nächsten Einschalten registriert (über die UI nicht erreichbar, weil das Dropdown dann gesperrt ist; nur automatisch getestet).
- `sync` führt aus: `Release` → `manager.unregister()` (gibt auch das Fallback-Kürzel frei, danach gibt es keins mehr; `hotkey.rs:219-261`), Effekt `{status: "", warning: false, balloon: None, released: true}`. `Register` → genau ein `manager.set_hotkey(want.hotkey.hotkey())`; Effekt aus `manager.message()` und `status.is_problem()`; `balloon` nur wenn erlaubt und Problem. `Register` und `Nothing` geben nie `released: true` zurück; `Nothing` ergibt immer `None`. Ohne Manager (Fenster-Fehler oder Capture-Modus): `Release` ergibt denselben Effekt wie mit Manager, nur ohne `unregister()`. `Register` mit `window_error = Some(s)` ergibt `{status: s.message(&want.hotkey.hotkey()), warning: true, balloon: None, released: false}`, ohne `window_error` `None`. Der Fehler bleibt dazu im Aufrufer gespeichert, deshalb erscheint die Warnung nach dem Laden und nach jedem erneuten Einschalten, nie bei „aus“.
- `Outstanding`: `sent` zählt +1 (saturierend), `arrived(n)` zieht `n` saturierend ab und gibt `rest == 0` zurück. Voraussetzung (in Task 4 getestet): der Worker antwortet auf jeden Befehl außer `Shutdown` mit genau einem Snapshot; der erste Snapshot nach dem Start gehört zu keinem Befehl.

- [ ] **Step 1: Worktree anlegen und Spec samt Plan committen**

Aus `D:\Dev\privat\nexpanel`:

```powershell
git worktree add -b feat/nexsearch-toggle-autostart-hint D:\Dev\privat\nexpanel-nexsearch-toggle main
Copy-Item docs\superpowers\specs\2026-11-30-nexsearch-toggle-autostart-design.md D:\Dev\privat\nexpanel-nexsearch-toggle\docs\superpowers\specs\
Copy-Item docs\superpowers\plans\2026-11-30-nexsearch-toggle-autostart.md D:\Dev\privat\nexpanel-nexsearch-toggle\docs\superpowers\plans\
Set-Location D:\Dev\privat\nexpanel-nexsearch-toggle
git add docs/superpowers/specs/2026-11-30-nexsearch-toggle-autostart-design.md docs/superpowers/plans/2026-11-30-nexsearch-toggle-autostart.md
git commit -m @'
docs: add spec and plan for NexSearch switch and autostart notice

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
'@
```

Erwartet: `HEAD is now at 97b0cd0 …` beim `worktree add`, ein Commit mit 2 neuen Dateien. `Copy-Item` (nicht `Move-Item`): beide Dateien bleiben im Hauptverzeichnis untracked erhalten. Vor einem späteren Merge durch den Nutzer müssen diese beiden Kopien im Hauptverzeichnis entfernt oder umbenannt werden, sonst bricht Git den Merge wegen überschriebener untracked Dateien ab (nicht Teil dieses Plans).

- [ ] **Step 2: Failing tests schreiben**

`config.rs`, neues Modul am Dateiende:

```rust
#[cfg(test)]
mod switch_tests {
    use super::*;
    fn load_raw(raw: &str) -> Config {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, raw).unwrap();
        load(&path).unwrap()
    }
    #[test]
    fn search_enabled_defaults_to_true_for_default_and_old_files() {
        assert!(Config::default().search_enabled);
        assert!(load_raw(r#"{"autostart":true}"#).search_enabled);
    }
    #[test]
    fn search_enabled_roundtrips_and_keeps_hotkey_and_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let config = Config {
            search_enabled: false,
            search_hotkey: SearchHotkey::WinAltSpace,
            search_position: SearchPosition::Top,
            ..Config::default()
        };
        save(&path, &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""search_enabled": false"#), "{text}");
        assert_eq!(load(&path).unwrap(), config);
    }
    #[test]
    fn invalid_search_enabled_becomes_true_and_other_values_survive() {
        for raw in ["\"false\"", "0", "1", "null", "[false]", "{}", "\"x\"", "2.5"] {
            let c = load_raw(&format!(
                r#"{{"autostart":true,"accent":"green","search_enabled":{raw}}}"#
            ));
            assert!(c.search_enabled, "{raw}");
            assert!(c.autostart && c.accent == Accent::Green, "{raw}");
        }
        assert!(!load_raw(r#"{"search_enabled":false}"#).search_enabled);
        assert!(load_raw(r#"{"search_enabled":true}"#).search_enabled);
    }
}
```

`settings_worker.rs`, eigenes Modul am Dateiende (der Task-4-Umbau lässt es unberührt):

```rust
#[cfg(test)]
mod outstanding_tests {
    use super::*;
    #[test]
    fn snapshot_is_current_only_when_nothing_newer_is_outstanding() {
        let o = Outstanding::default();
        assert!(o.arrived(1), "first snapshot answers no command");
        o.sent();
        o.sent();
        assert!(!o.arrived(1), "answer to the first of two commands");
        assert!(o.arrived(1));
        o.sent();
        o.sent();
        o.sent();
        assert!(o.arrived(3), "several drained at once: the newest is current");
        o.sent();
        o.sent();
        assert!(!o.arrived(1));
        assert!(o.arrived(5), "surplus saturates at zero");
    }
}
```

`hotkey_sync.rs`: nur der Testteil, die Typen noch nicht. Hilfen und Tests (Mock zählt `registered`/`unregistered`; Ergebnisse der Reihe nach, danach `Ok`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::{Hotkey, HotkeyBackend, HotkeyError};
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};
    const A: SearchHotkey = SearchHotkey::AltSpace;
    const C: SearchHotkey = SearchHotkey::CtrlAltSpace;
    const W: SearchHotkey = SearchHotkey::WinAltSpace;
    const TAKEN: Result<(), HotkeyError> = Err(HotkeyError::Conflict);
    #[derive(Default)]
    struct Log { registered: Vec<Hotkey>, unregistered: usize }
    struct Mock { log: Rc<RefCell<Log>>, results: VecDeque<Result<(), HotkeyError>> }
    impl HotkeyBackend for Mock {
        fn register(&mut self, h: Hotkey) -> Result<(), HotkeyError> {
            self.log.borrow_mut().registered.push(h);
            self.results.pop_front().unwrap_or(Ok(()))
        }
        fn unregister(&mut self) -> Result<(), HotkeyError> {
            self.log.borrow_mut().unregistered += 1;
            Ok(())
        }
    }
    fn rig(r: Vec<Result<(), HotkeyError>>) -> (HotkeyControl, HotkeyManager<Mock>, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        let m = HotkeyManager::new(Mock { log: log.clone(), results: r.into() }, Hotkey::ALT_SPACE);
        (HotkeyControl::default(), m, log)
    }
    fn want(enabled: bool, hotkey: SearchHotkey) -> Want { Want { enabled, hotkey } }
```

```rust
    #[test]
    fn decide_table() {
        use {Action::*, Applied::*};
        let cases = [
            (Unset, want(true, A), Register { balloon: true }, On(A)),
            (Unset, want(false, A), Release, Off),
            (Off, want(true, A), Register { balloon: false }, On(A)),
            (Off, want(false, C), Nothing, Off),
            (On(A), want(true, A), Nothing, On(A)),
            (On(A), want(true, C), Register { balloon: true }, On(C)),
            (On(A), want(false, A), Release, Off),
        ];
        for (applied, w, action, next) in cases {
            assert_eq!(decide(applied, w), (action, next), "{applied:?} {w:?}");
        }
    }
    #[test]
    fn enabled_start_registers_once_and_balloons_on_conflict() {
        let (mut ctl, mut m, log) = rig(vec![TAKEN]);
        let e = ctl.sync(Some(&mut m), None, want(true, A)).unwrap();
        assert!(e.warning && !e.released);
        assert_eq!(e.balloon.as_deref(), Some(e.status.as_str()));
        assert_eq!(log.borrow().registered, vec![Hotkey::ALT_SPACE]);
    }
    #[test]
    fn disabled_start_never_registers() {
        let (mut ctl, mut m, log) = rig(vec![]);
        let e = ctl.sync(Some(&mut m), None, want(false, A)).unwrap();
        assert_eq!((e.status.as_str(), e.warning, e.balloon), ("", false, None));
        assert!(log.borrow().registered.is_empty() && !ctl.accepts_hotkey());
    }
    #[test]
    fn off_then_on_with_same_hotkey_registers_again_without_balloon() {
        let (mut ctl, mut m, log) = rig(vec![]);
        ctl.sync(Some(&mut m), None, want(true, A));
        assert!(ctl.sync(Some(&mut m), None, want(false, A)).unwrap().released);
        assert!(!ctl.accepts_hotkey());
        let e = ctl.sync(Some(&mut m), None, want(true, A)).unwrap();
        assert!(!e.warning && e.balloon.is_none() && ctl.accepts_hotkey());
        assert_eq!(log.borrow().registered, vec![Hotkey::ALT_SPACE; 2]);
        assert_eq!(log.borrow().unregistered, 1);
    }
    #[test]
    fn repeating_the_same_state_does_nothing() {
        let (mut ctl, mut m, log) = rig(vec![]);
        assert!(ctl.sync(Some(&mut m), None, want(true, A)).is_some());
        assert!(ctl.sync(Some(&mut m), None, want(true, A)).is_none());
        ctl.sync(Some(&mut m), None, want(false, A));
        assert!(ctl.sync(Some(&mut m), None, want(false, A)).is_none());
        assert_eq!((log.borrow().registered.len(), log.borrow().unregistered), (1, 1));
    }
    #[test]
    fn hotkey_change_while_off_registers_at_turn_on_without_balloon() {
        let (mut ctl, mut m, log) = rig(vec![Ok(()), TAKEN]);
        ctl.sync(Some(&mut m), None, want(true, A));
        ctl.sync(Some(&mut m), None, want(false, A));
        assert!(ctl.sync(Some(&mut m), None, want(false, C)).is_none());
        assert_eq!(log.borrow().registered.len(), 1, "nothing registered while off");
        let e = ctl.sync(Some(&mut m), None, want(true, C)).unwrap();
        assert!(e.warning && e.balloon.is_none(), "conflict at turn-on: settings hint only");
        assert_eq!(log.borrow().registered, vec![Hotkey::ALT_SPACE, C.hotkey()]);
    }
    #[test]
    fn conflict_then_off_then_on_retries_once_silently() {
        let (mut ctl, mut m, log) = rig(vec![TAKEN, TAKEN]);
        assert!(ctl.sync(Some(&mut m), None, want(true, A)).unwrap().balloon.is_some());
        ctl.sync(Some(&mut m), None, want(false, A));
        assert_eq!(log.borrow().unregistered, 0, "nothing was registered");
        let e = ctl.sync(Some(&mut m), None, want(true, A)).unwrap();
        assert!(e.warning && e.balloon.is_none());
        assert_eq!(log.borrow().registered.len(), 2);
    }
    #[test]
    fn off_releases_the_fallback_hotkey_and_leaves_none_behind() {
        let (mut ctl, mut m, log) = rig(vec![Ok(()), TAKEN, Ok(())]);
        ctl.sync(Some(&mut m), None, want(true, A));
        let e = ctl.sync(Some(&mut m), None, want(true, C)).unwrap();
        assert!(e.balloon.as_deref().unwrap().contains("Weiterhin aktiv: Alt+Leertaste"));
        assert_eq!(m.fallback(), Some(Hotkey::ALT_SPACE));
        ctl.sync(Some(&mut m), None, want(false, C));
        assert_eq!((log.borrow().unregistered, m.fallback(), m.status()), (2, None, HotkeyStatus::Inactive));
        let e = ctl.sync(Some(&mut m), None, want(true, C)).unwrap();
        assert!(!e.warning && e.balloon.is_none());
        assert_eq!(log.borrow().registered.last(), Some(&C.hotkey()));
        assert_eq!(m.fallback(), None);
    }
    #[test]
    fn balloon_on_change_only_for_a_problem() {
        let (mut ctl, mut m, _) = rig(vec![Ok(()), Ok(()), TAKEN]);
        ctl.sync(Some(&mut m), None, want(true, A));
        assert!(ctl.sync(Some(&mut m), None, want(true, C)).unwrap().balloon.is_none());
        assert!(ctl.sync(Some(&mut m), None, want(true, W)).unwrap().balloon.is_some());
    }
    #[test]
    fn missing_hotkey_window_warns_only_while_enabled() {
        let down = Some(HotkeyStatus::Failed(5));
        let mut ctl = HotkeyControl::default();
        let e = ctl.sync::<Mock>(None, down, want(false, A)).unwrap();
        assert!(!e.warning && e.status.is_empty(), "off: no warning");
        let e = ctl.sync::<Mock>(None, down, want(true, A)).unwrap();
        assert!(e.warning && e.status.contains("Fehler 5") && e.balloon.is_none());
        ctl.sync::<Mock>(None, down, want(false, A));
        let e = ctl.sync::<Mock>(None, down, want(true, A)).unwrap();
        assert!(e.warning, "warning is shown again after turning on");
    }
}
```

- [ ] **Step 3: Rot bestätigen**

Run: `Set-Location D:\Dev\privat\nexpanel-nexsearch-toggle; Invoke-NexCargo test -j 2 --locked -p nexpanel --lib --no-run`
Expected: Kompilierfehler, nicht Testfehler: `error[E0560]`/`E0609` zu `search_enabled` in `Config`, `error[E0412]`/`E0433` zu `Applied`, `Want`, `HotkeyControl`, `decide`, `Outstanding`. (Dazu `pub mod hotkey_sync;` in `lib.rs` bereits eintragen, sonst wird die Datei nicht kompiliert.)

- [ ] **Step 4: Implementieren**

- `config.rs`: `fn lenient_true<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error>` (`Value::deserialize`, dann `as_bool().unwrap_or(true)`); Feld `#[serde(deserialize_with = "lenient_true")] pub search_enabled: bool` mit Doc-Kommentar, vor `search_hotkey`; `Default` setzt `true`.
- `hotkey_sync.rs`: Typen und Funktionen laut „Entscheidungen“ oben, Kopf-Doc beschreibt die Regeln für Tray-Meldungen. `HotkeyControl { applied: Applied }` speichert nach jedem `sync` das `next` aus `decide`, auch wenn kein Manager da ist.
- `settings_worker.rs`: `pub struct Outstanding(std::cell::Cell<u32>)` mit `#[derive(Default)]` und den zwei Methoden.
- `main.slint:102`: `in-out property<bool> search-enabled:true;` direkt unter `autostart`. `config_from` (`main.rs:315-330`): `search_enabled: app.get_search_enabled()`. `apply_config` (`:346-363`): `app.set_search_enabled(c.search_enabled);`.

- [ ] **Step 5: Grün bestätigen**

Run: `Invoke-NexCargo test -j 2 --locked -p nexpanel --no-run` — Expected: `Finished`, Lib und Binary kompilieren.
Run: `Invoke-NexCargo test -j 2 --locked -p nexpanel --lib switch_tests; Invoke-NexCargo test -j 2 --locked -p nexpanel --lib hotkey_sync; Invoke-NexCargo test -j 2 --locked -p nexpanel --lib outstanding_tests` — Expected: je `test result: ok.`, 3 + 10 + 1 Tests.
Run: `Invoke-NexCargo test -j 2 --locked -p nexpanel --lib config::` — Expected: alle bisherigen Config-Tests weiter grün.

- [ ] **Step 6: Commit**

```powershell
Invoke-NexCargo fmt --all
git add apps/desktop/src/config.rs apps/desktop/src/hotkey_sync.rs apps/desktop/src/lib.rs apps/desktop/src/settings_worker.rs apps/desktop/src/main.rs apps/desktop/ui/main.slint
git commit -m @'
feat(search): add search_enabled setting and hotkey decision logic

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
'@
```

Erwartet: `cargo fmt` ohne Ausgabe, ein Commit.

---

### Task 2: NexSearch-Schalter verdrahten (Teil 1, UI und Laufzeit)

**Files:**
- Modify: `apps/desktop/src/search_controller.rs:408-415` (neue Methode nach `toggle`)
- Modify: `apps/desktop/src/main.rs`: `:99-108` (`save_tab_if_changed`), `:196-197` (Typ `HotkeySync`), `:508` (Sender), `:633-665` (`app_command`, `quit_tx` `:638`/`:659`), `:736-787` (Hotkey-Block), `:857-872`, `:897-905`, `:908-920`, `:1060`, `:1063`, `:1161-1175`, `:1232`; Test in `mod tests` (`:1413`)
- Modify: `apps/desktop/ui/main.slint:306-312` (NexSearch-Karte)
- Modify: `docs/testing.md`: neuer Abschnitt nach `:290` (vor `## NexSearch: Launcher mit shell:AppsFolder`, `:292`)

**Interfaces:**
- Consumes: Task 1 (`Want`, `HotkeyControl`, `SyncEffect`, `Outstanding`, `Config.search_enabled`, Property `search-enabled`).
- Produces: `SearchController::close(&self)` (öffentlich, ruft das private `State::hide` `search_controller.rs:180`); in `main.rs` `type HotkeySync = Rc<dyn Fn(&MainWindow, Want)>` und `send_settings: Rc<dyn Fn(Command)>` (zählt über `Outstanding`; später auch von Task 5 genutzt); `save_tab_if_changed(app: &MainWindow, send: &dyn Fn(Command), saved: &Cell<i32>)`.

**Entscheidungen:**
- Sämtliche Sendungen von `Command::Save`/`Reset` laufen über `send_settings`; nur `Command::Shutdown` (`:1392`) nicht. In der Tick-Schleife werden alle wartenden Snapshots gezählt (`Outstanding::arrived`), der neueste wird nur angewendet, wenn `arrived(..)` `true` liefert. Ist noch ein Befehl offen, wird der ganze Block (`:1161-1175`: `apply_config`, Kürzel, Tab, Fehlertext, `blocked`, `settings-ready`) übersprungen, denn der Snapshot zum letzten Befehl folgt sicher (Invariante 1 in Task 4). Sonst könnte ein alter Snapshot den Schalter zurückstellen und das nächste Speichern einer anderen Einstellung den alten Wert dauerhaft übernehmen. Wie schon bisher, wenn mehrere Snapshots zusammen eintreffen, kann dabei der Fehlertext eines älteren Befehls entfallen.
- Der Hotkey-Handler prüft `search_gate: Rc<Cell<bool>>`, gesetzt aus `HotkeyControl::accepts_hotkey()` unmittelbar nach jedem `sync` auf dem UI-Thread. Ein schon eingereihter `WM_HOTKEY` läuft später auf demselben Thread und sieht dadurch „aus“.
- Beim `released`-Effekt ruft die Closure `search.close()`, falls `search` vorhanden ist (`Option`, im Capture-Modus und nach einem Fensterfehler `None`, `main.rs:717-735`; schließt ein offenes Fenster, verwirft laufende Anfragen über `seq`, `search_controller.rs:185`).
- Der Fehler beim Anlegen des Hotkey-Fensters (`:756-761`) wird nur geloggt und als `Option<HotkeyStatus>` in der Closure gehalten; `set_hotkey_status`/`set_hotkey_warning` setzt allein der Effekt.
- Ein Klick löst `sync` mit den UI-Werten aus (`:869`), ein aktueller Snapshot (`:1163`) mit `s.config.search_enabled` und `s.config.search_hotkey`.
- Slint-Zustände der NexSearch-Karte: **wird geladen** (`!settings-ready`): Checkbox und beide Dropdowns gesperrt, keine Hinweiszeile. **Aus** (`settings-ready && !search-enabled`): Checkbox bedienbar und abgewählt, beide Dropdowns gesperrt und gedimmt (`Dropdown` dimmt bei `enabled:false`, `dropdown.slint:25`), Werte bleiben sichtbar, Hinweiszeile zum Kürzel ausgeblendet. **Ein**: wie bisher. Die Checkbox ist ein `std-widgets` `CheckBox` und damit per Tab und Leertaste bedienbar. Sie wird mit `checked<=>root.search-enabled` gebunden, nicht mit `checked:`: Der `CheckBox` setzt `checked` beim Klick selbst (`i-slint-compiler-1.18.1/widgets/*/checkbox.slint`, `root.checked = !root.checked`). Eine einseitige Bindung ist danach aufgehoben, und der Schalter würde nach fehlgeschlagenem Speichern oder Zurücksetzen nicht mehr nachziehen. Die übrigen Checkboxen haben denselben Fehler schon heute. Dieser Plan ändert nur die NexSearch- und (Task 5) die Autostart-Checkbox.

- [ ] **Step 1: Failing test schreiben** (`main.rs`, `mod tests`)

```rust
#[test]
fn search_switch_leads_the_nexsearch_card_and_locks_its_fields() {
    let ui: String = include_str!("../ui/main.slint").split_whitespace().collect();
    let switch = ui
        .find(r#"CheckBox{text:"NexSearchaktivieren";checked<=>root.search-enabled;enabled:root.settings-ready;"#)
        .expect("switch");
    assert!(switch < ui.find(r#"Hint{text:"NEXSEARCH-HOTKEY";}"#).unwrap());
    assert_eq!(
        ui.matches("enabled:root.settings-ready&&root.search-enabled;toggled").count(),
        2,
        "hotkey and position dropdown"
    );
    assert!(ui.contains(r#"ifroot.hotkey-status!=""&&root.search-enabled:Hint"#));
}
```

- [ ] **Step 2: Rot bestätigen**

Run: `BIN search_switch`
Expected: Test kompiliert, schlägt fehl mit `panicked … switch` (`expect("switch")` auf `None`).

- [ ] **Step 3: Slint ändern** (`main.slint:306-312`). Erste Zeile der Karte, `VerticalLayout{padding:14px;spacing:12px;`, wird gefolgt von:

```slint
 CheckBox{text:"NexSearch aktivieren";checked<=>root.search-enabled;enabled:root.settings-ready;toggled=>{root.dropdown-open=false;root.save-settings();}}
```

Beide `Dropdown`-Zeilen (`:308`, `:311`) erhalten `enabled:root.settings-ready&&root.search-enabled;`; die Hinweiszeile `:309` wird `if root.hotkey-status!=""&&root.search-enabled: Hint{…}`. Die Strings `root.tab==4:VerticalLayout{spacing:12px` und `position-names:["Mitte","Oben"];` (bestehende Tests `main.rs:1556`, `search_controller.rs:446`) dürfen sich nicht ändern.

- [ ] **Step 4: Rust verdrahten**
  1. `SearchController::close(&self)`: `self.state.hide(&self.win);` (unbedingt, auch ohne sichtbares Fenster; `hide` ist dann harmlos).
  2. Hinter `settings_worker::spawn()` (`:508`): `Rc<Outstanding>` und `send_settings: Rc<dyn Fn(Command)>` (`tx.send(c).is_ok()` zählt `sent()`); `stx` bleibt nur für `Shutdown`. `save_tab_if_changed` und alle Aufrufer (`:659`, `:868`, `:903`, `:916`, `:1232`) wechseln auf `send_settings`.
  3. Hotkey-Block (`:736-787`): `search_gate` anlegen; Handler `if !search_gate.get() { return; }` vor `search.toggle(…)`; Fehlerzweig nur `log::error!` und `window_error = Some(HotkeyStatus::from(error))`; neue `sync_hotkey`-Closure mit `HotkeyControl`, ruft `control.sync(hotkey.borrow_mut().as_mut(), window_error, want)`, setzt `search_gate`, danach (Borrow bereits freigegeben) `set_hotkey_status`, `set_hotkey_warning`, bei `released` `search.close()` (falls vorhanden), bei `balloon` `tray::notify("NexPanel", &text)`.
  4. Klickpfad (`:869`): `sync_hotkey(&a, Want { enabled: a.get_search_enabled(), hotkey: SearchHotkey::from_index(a.get_hotkey_index()) })`. Tick (`:1161-1175`): alle Snapshots einsammeln und zählen; `arrived(n)` nur bei `n > 0` aufrufen. Bei `true` den neuesten anwenden, nach `apply_config` `tick_sync_hotkey(&a, Want { enabled: s.config.search_enabled, hotkey: s.config.search_hotkey })`; bei `false` den ganzen Block überspringen.

- [ ] **Step 5: Grün bestätigen**

Run: `BIN search_switch` — Expected: 1 Test ok.
Run: `BIN` — Expected: alle Binary-Tests ok (u. a. `tab_constants_match_slint`, `panel_size_is_fixed_in_slint`).
Run: `BIN settings_dropdown_labels` — Expected: ok (bestehender Test in `search_controller.rs:446`, Binary-Modul).
Run: `Invoke-NexCargo clippy -j 2 --locked -p nexpanel --all-targets '--' -D warnings` — Expected: `Finished`, keine Warnungen.

- [ ] **Step 6: `docs/testing.md` ergänzen.** Neuer Abschnitt „NexSearch: Ein/Aus-Schalter (feat/nexsearch-toggle-autostart-hint)“ nach `:290`. Inhalt: Verweis auf die automatischen Tests (`hotkey_sync`, `config::switch_tests`, `settings_worker::outstanding_tests`), Satz „Alle Handtests dieses Abschnitts sind **nicht ausgeführt**: Sie starten die App und bleiben es, bis der Defender-Vorfall geklärt ist.“ und diese Tabelle (Nr., Aktion, Erwartung):

| Nr. | Aktion | Erwartung |
|---|---|---|
| S19 | Einstellungen > NexSearch: „NexSearch aktivieren“ abwählen | Kürzel sofort frei (anderes Programm kann es registrieren, z. B. PowerToys Run); beide Dropdowns gesperrt und gedimmt, Werte sichtbar; Kürzel-Hinweis weg; Tastatur: Tab erreicht die Checkbox, Leertaste schaltet |
| S20 | Aus: Kürzel drücken; wieder anwählen | Aus: nichts passiert. An: Kürzel öffnet die Suche sofort, ohne Neustart; Kürzel und Position wie zuvor |
| S21 | Testprofil (`LOCALAPPDATA` auf Testordner) mit `"search_enabled": false` starten | Kein Log `Hotkey … registriert`, Kürzel für andere Programme frei, keine Sprechblase, kein Hinweis im Tab |
| S22 | Kürzel belegt (PowerToys Run mit Alt+Space), Schalter ausschalten und einschalten | Schalter bleibt an, Orange-Hinweis nur im Einstellungs-Tab, **keine** Sprechblase, jedes Einschalten versucht erneut (ein Logeintrag je Versuch) |
| S23 | Wie S16 (Fallback aktiv), dann ausschalten | Auch die weiter aktive alte Kombination ist frei |
| S24 | Testprofil: `settings.json` durch ein gleichnamiges Verzeichnis ersetzen, Schalter ausschalten | Fehlertext, Schalter springt zurück auf „an“, Kürzel wieder registriert, bei Konflikt keine Sprechblase |
| S25 | „Einstellungen zurücksetzen“ bei ausgeschaltetem Schalter | Schalter an, Kürzel registriert |
| S26 | `settings.json` ohne Feld bzw. mit `"search_enabled":"nein"` | Schalter an, übrige Werte erhalten; unlesbare Datei: Standardwerte, ebenfalls an |
| S27 | Zweimal schnell hintereinander aus/an klicken | Endzustand „an“, Log zeigt je Einschalten höchstens eine Registrierung, keine Sprechblase |

Danach der Satz: „Nicht von Hand auslösbar und deshalb als nicht getestet vermerkt: Schließen eines offenen Suchfensters beim Ausschalten (es schließt sich schon beim Fokusverlust, den der Klick im Panel auslöst), ein bereits eingereihter Tastendruck beim Ausschalten und ein Kürzelwechsel bei ausgeschaltetem Schalter (Dropdown dann gesperrt; nur durch `hotkey_sync::tests` abgedeckt). `SearchController::close` und der Gate-Check im Handler haben keinen automatischen Test (brauchen ein Fenster).“

- [ ] **Step 7: Commit**

```powershell
Invoke-NexCargo fmt --all
git add apps/desktop/src/main.rs apps/desktop/src/search_controller.rs apps/desktop/ui/main.slint docs/testing.md
git commit -m @'
feat(search): NexSearch switch in settings

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
'@
```

---

### Task 3: Autostart-Zustände und Registry-Schnittstelle (Teil 2, Grundlage)

**Files:**
- Modify: `apps/desktop/src/platform.rs`: neue Typen vor `read_autostart` (`:272`); `read_autostart` (`:273-292`) wird zum Einzeiler über die neue Funktion; Stub-Abschnitt `:345-352` und `:374-377`; Tests im bestehenden `mod tests` (`:480-644`)
- Create: `apps/desktop/src/autostart.rs`
- Modify: `apps/desktop/src/lib.rs` (`pub mod autostart;` vor `pub mod clock;`)

**Interfaces:**
- Produces in `platform`: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum AutostartState { Active, Missing, OtherCommand, DisabledInTaskManager }` mit `pub fn is_active(self) -> bool`; `pub fn classify_autostart(run: Option<&str>, exe: &str, approved: Option<&[u8]>) -> AutostartState`; `pub fn read_autostart_state() -> std::io::Result<AutostartState>`; `#[cfg(not(windows))] pub type AutostartValue = Option<()>;` (Windows: bestehendes `:312`).
- Produces in `autostart`: `pub enum Notice { None, EntryMissing, OtherCommand, DisabledInTaskManager }` (Clone, Copy, Debug, PartialEq, Eq) mit `pub fn code(self) -> i32` (0, 1, 2, 3); `pub type Known = Result<AutostartState, String>`; `pub fn notice(wish: bool, known: &Known) -> Notice`; `pub fn registry_write_needed(enabled: bool, state: AutostartState) -> bool`; `pub trait AutostartPort { type Saved; fn read(&self) -> io::Result<AutostartState>; fn saved(&self) -> io::Result<Self::Saved>; fn write(&self, enabled: bool) -> io::Result<()>; fn restore(&self, saved: Self::Saved) -> io::Result<()>; }`; `pub struct SystemAutostart;` (Saved = `platform::AutostartValue`, delegiert an `read_autostart_state`, `autostart_value`, `write_autostart`, `restore_autostart`); `#[cfg(test)] pub(crate) mod fake` mit `FakePort` (Clone, geteilter Zustand über `Arc<Mutex<…>>`, weil `spawn_with` `Send` verlangt), `Call { Read, Saved, Write(bool), Restore }` (Copy, Debug, PartialEq, Eq).
- `FakePort`-API: `new(state: AutostartState) -> Self`, `state(&self) -> AutostartState`, `calls(&self) -> Vec<Call>`, `writes(&self) -> Vec<bool>`, `fail_read(&self, on: bool)`, `fail_reads_after(&self, n: usize)` (die ersten `n` Lesevorgänge nach dem Aufruf gelingen, danach Fehler), `fail_write(&self, on: bool)`, `fail_restore(&self, on: bool)`, `set_state(&self, state: AutostartState)` (Änderung von außen, wird nicht protokolliert). Modell: `write(true)` setzt `Active`, `write(false)` setzt `Missing`, `saved()` liefert den aktuellen Zustand, `restore(s)` setzt ihn zurück; jeder Aufruf wird protokolliert, auch fehlschlagende.

**Entscheidungen:**
- `classify_autostart`: `run` `None` oder nur Leerraum → `Missing`; sonst `!autostart_matches(run, exe)` → `OtherCommand` (hat Vorrang vor dem Task-Manager-Flag); sonst `approved` `None` oder `startup_approved_enabled` → `Active`, sonst `DisabledInTaskManager`. `read_autostart_state` liest `StartupApproved` nur, wenn der Run-Wert passt (wie heute `:285-288`); Lese- und `current_exe`-Fehler bleiben `Err`.
- `notice`: nur `(wish == true, Ok(Missing|OtherCommand|DisabledInTaskManager))` ergibt einen Hinweis; Wunsch aus oder Zustand `Active` oder `Err` ergibt `None`.
- `registry_write_needed`: `enabled` → `state != Active`; `!enabled` → `state == Active`. `state` ist immer frisch gelesen (Task 4); bei einem Lesefehler wird die Funktion nicht aufgerufen. Aus schreibt nur, wenn der eigene Eintrag aktiv ist; ein fehlender, fremder oder im Task-Manager deaktivierter Eintrag bleibt unangetastet.

- [ ] **Step 1: Failing tests schreiben**

`platform.rs` (in `mod tests`):

```rust
#[test]
fn classifies_autostart_states() {
    use AutostartState::*;
    let exe = r"C:\NexPanel\nexpanel.exe";
    let (ours, old) = (autostart_command(exe), autostart_command(r"C:\old\nexpanel.exe"));
    let (ours, old) = (ours.as_str(), old.as_str());
    assert_eq!(classify_autostart(None, exe, None), Missing);
    assert_eq!(classify_autostart(Some(""), exe, None), Missing);
    assert_eq!(classify_autostart(Some("  "), exe, Some(&[0x03])), Missing);
    assert_eq!(classify_autostart(Some(old), exe, None), OtherCommand);
    assert_eq!(classify_autostart(Some(exe), exe, None), OtherCommand);
    assert_eq!(classify_autostart(Some(old), exe, Some(&[0x03])), OtherCommand);
    assert_eq!(classify_autostart(Some(ours), exe, None), Active);
    assert_eq!(classify_autostart(Some(ours), exe, Some(&[])), Active);
    assert_eq!(classify_autostart(Some(ours), exe, Some(&[0x02, 0, 0, 0])), Active);
    assert_eq!(classify_autostart(Some(ours), exe, Some(&[0x03, 0, 0, 0])), DisabledInTaskManager);
    assert!(Active.is_active());
    assert!([Missing, OtherCommand, DisabledInTaskManager].iter().all(|s| !s.is_active()));
}
```

`autostart.rs` (Testmodul; `use AutostartState::*` und `Notice` qualifiziert wegen gleicher Variantennamen):

```rust
#[test]
fn notice_only_when_wish_and_windows_disagree() {
    use AutostartState as S;
    let err: Known = Err("x".into());
    for (wish, known, want) in [
        (true, Ok(S::Missing), Notice::EntryMissing),
        (true, Ok(S::OtherCommand), Notice::OtherCommand),
        (true, Ok(S::DisabledInTaskManager), Notice::DisabledInTaskManager),
        (true, Ok(S::Active), Notice::None),
        (false, Ok(S::Missing), Notice::None),
        (false, Ok(S::OtherCommand), Notice::None),
        (false, Ok(S::DisabledInTaskManager), Notice::None),
        (true, err.clone(), Notice::None),
        (false, err, Notice::None),
    ] {
        assert_eq!(notice(wish, &known), want, "{wish} {known:?}");
    }
    assert_eq!(
        [Notice::None, Notice::EntryMissing, Notice::OtherCommand, Notice::DisabledInTaskManager].map(Notice::code),
        [0, 1, 2, 3]
    );
}
#[test]
fn registry_write_is_needed_only_when_it_changes_something_of_ours() {
    use AutostartState as S;
    for s in [S::Missing, S::OtherCommand, S::DisabledInTaskManager] {
        assert!(registry_write_needed(true, s), "{s:?} on");
        assert!(!registry_write_needed(false, s), "{s:?} off");
    }
    assert!(!registry_write_needed(true, S::Active));
    assert!(registry_write_needed(false, S::Active));
}
#[test]
fn fake_port_models_the_registry_and_records_calls() {
    let p = fake::FakePort::new(AutostartState::OtherCommand);
    let saved = p.saved().unwrap();
    p.write(true).unwrap();
    assert_eq!(p.state(), AutostartState::Active);
    p.restore(saved).unwrap();
    assert_eq!(p.state(), AutostartState::OtherCommand);
    p.write(false).unwrap();
    assert_eq!(p.state(), AutostartState::Missing);
    assert_eq!(p.calls(), [fake::Call::Saved, fake::Call::Write(true), fake::Call::Restore, fake::Call::Write(false)]);
    p.fail_write(true);
    assert!(p.write(true).is_err() && p.writes() == [true, false, true]);
}
```

- [ ] **Step 2: Rot bestätigen**

Run: `Invoke-NexCargo test -j 2 --locked -p nexpanel --lib --no-run`
Expected: `error[E0433]`/`E0425`/`E0412` zu `AutostartState`, `classify_autostart`, `Notice`, `Known`, `notice`, `registry_write_needed`, `fake` (Modul `autostart` ist in `lib.rs` eingetragen).

- [ ] **Step 3: Implementieren.** `read_autostart_state` ersetzt den Rumpf von `read_autostart` (Registry-Pfade und Fehlerbehandlung `:273-292` unverändert, aber mit `classify_autostart`); `read_autostart` bleibt bis Task 4 als `read_autostart_state().map(AutostartState::is_active)`, damit Worker und `main.rs:457` weiter kompilieren. Nicht-Windows-Stubs: `read_autostart_state() -> Ok(Missing)`, `AutostartValue`-Alias, Stubs `:346`/`:350` auf den Alias.
- [ ] **Step 4: Grün bestätigen**

Run: `LIB platform::; Invoke-NexCargo test -j 2 --locked -p nexpanel --lib autostart::` — Expected: ok, die bestehenden `platform`-Tests (`startup_approved_byte_patterns`, `autostart_value_must_match_current_exe`) weiter grün; 1 + 3 neue Tests.
Run: `Invoke-NexCargo test -j 2 --locked -p nexpanel --no-run` — Expected: `Finished`.
- [ ] **Step 5: Commit**

```powershell
Invoke-NexCargo fmt --all
git add apps/desktop/src/platform.rs apps/desktop/src/autostart.rs apps/desktop/src/lib.rs
git commit -m @'
refactor(autostart): classify Windows autostart state behind a port

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
'@
```

---

### Task 4: Einstellungs-Worker führt Wunsch und Windows-Zustand getrennt (Teil 2, Kern)

**Files:**
- Modify: `apps/desktop/src/settings_worker.rs`: `Command` (`:6-10`), `Snapshot` (`:11-15`), `spawn`/`spawn_with_path` (`:16-133`) werden zu `spawn`/`spawn_with` plus `Core`; `may_save`/`save_file` (`:135-164`) bleiben; Tests `:165-209` werden umgebaut (Task-1-Modul `outstanding_tests` bleibt)
- Modify: `apps/desktop/src/platform.rs` (`read_autostart` entfernen)
- Modify: `apps/desktop/src/main.rs:457` (Diagnose) auf `platform::read_autostart_state()`
- Modify: `apps/desktop/src/config.rs:192` (Doc-Kommentar zu `autostart`: gespeicherter Wunsch, `Save` ignoriert ihn)

**Interfaces:**
- Consumes: `autostart::{AutostartPort, SystemAutostart, Notice, Known, notice, registry_write_needed}`, `platform::AutostartState`, Test-`FakePort`/`Call` (Task 3); `config::{load, save, backup_corrupt}`; `save_file` und `may_save` (unverändert).
- Produces: `pub enum Command { Save(Config), Reset, SetAutostart(bool), DismissAutostartNotice, Shutdown }`; `pub struct Snapshot { pub config: Config, pub error: String, pub blocked: bool, pub notice: Notice }` (`config.autostart` = **Windows-Zustand** `known == Ok(Active)`, wie bisher; der Wunsch bleibt im Worker); `pub fn spawn() -> (Sender<Command>, Receiver<Snapshot>, JoinHandle<Result<(), String>>)` (unverändert, nutzt `SystemAutostart`); `fn spawn_with<P: AutostartPort + Send + 'static>(path: impl FnOnce() -> io::Result<PathBuf> + Send + 'static, port: P) -> (…gleicher Rückgabetyp)`; privat `struct Core<P: AutostartPort>` mit `fn load(path: io::Result<PathBuf>, port: P) -> (Self, Snapshot)` und `fn handle(&mut self, command: Command) -> Snapshot` (nie mit `Shutdown` aufgerufen).
- Invarianten: (1) Jeder Befehl außer `Shutdown` ergibt genau einen Snapshot (auch bei Sperre und Fehlern). (2) `Core.current.autostart` ist der Wunsch; nur `SetAutostart` und `DismissAutostartNotice` ändern ihn, und `Reset` einer unlesbaren Datei setzt ihn auf den Windows-Zustand. (3) Nur `SetAutostart` ruft `port.saved()`, `write` und `restore`; es liest davor und nach jedem `saved`, `write` oder `restore` den Zustand mit `read`. Sonst wird `read` nur beim Laden aufgerufen.

**Entscheidungen (Verhalten von `Core`):**
- **Laden:** Datei laden wie bisher (Fehlertext und `blocked` unverändert, `:34-40`); danach `known = port.read()` (`Err(e)` → `Err(e.to_string())` und `" Autostart nicht lesbar: {e}"` an den Fehlertext, `:41-46`); `current.autostart` bleibt der Wert aus der Datei (bei unlesbarer Datei `false`). Ist `notice(..) != None`, genau eine `log::warn!`-Zeile mit Art der Abweichung. Keine Registry-Änderung.
- **`Save(c)`:** gesperrt → Ablehnung wie bisher (`:64-76`, Text unverändert, `last_failure` gesetzt). Sonst `next = c` mit `next.autostart = current.autostart` (der Wert der UI wird ignoriert); `save_file`; Erfolg: `current = next`, `blocked = false`; Fehler: `current` unverändert, Fehlertext `Einstellungen konnten nicht gespeichert werden: {e}`. Kein Port-Aufruf.
- **`Reset`:** `next = Config::default()`, `next.autostart` = bei lesbarer Datei der Wunsch (`current.autostart`), bei `blocked` (unlesbar) `known == Ok(Active)`: ein unlesbarer Wunsch ist nicht rekonstruierbar, der Windows-Zustand hält Checkbox, Wunsch und Registry konsistent und die Registry bleibt unberührt. `save_file(.., reset = true)` wie bisher (Sicherung `*.corrupt-*.json`). `search_enabled` wird durch `Default` `true`. Kein Port-Aufruf.
- **`SetAutostart(enabled)`:** gesperrt → Ablehnung (kein Port-Aufruf). Sonst zuerst `known = port.read()`, denn der beim Start gelesene Stand kann veraltet sein: Sonst könnte „Aus“ einen inzwischen fremden Eintrag löschen oder „Ein“ einen inzwischen fehlenden Eintrag nicht anlegen. Lesefehler → abbrechen mit `Autostart nicht lesbar: {e}`; Wunsch, Datei und Registry bleiben unverändert (die Spec sieht bei nicht lesbarer Registry keine Aktionen vor). Dann `need = registry_write_needed(enabled, state)` mit dem frisch gelesenen Zustand `state`. Ablauf: (a) `need`: `saved = port.saved()` (Fehler → abbrechen, nichts geändert), `port.write(enabled)` (Fehler → abbrechen, siehe Tabelle); (b) `next = current.clone()` mit `autostart = enabled`; `save_file(.., reset = false)`; (c) Dateifehler und `need` → `port.restore(saved)`; (d) bei jeder Registry-Beteiligung (a–c) `known = port.read()` nachlesen (`Err` → `Err(text)`, Fehlertext um `" Autostart nicht lesbar: {e}"` ergänzen). Erfolg setzt `current = next`.
- **`DismissAutostartNotice`:** gesperrt → Ablehnung. Wirkt nur, wenn `notice(wish, &known) != None`, sonst No-op (auch ein veralteter Klick nach „Wieder aktivieren“). Speichert `current` mit `autostart = false`; Dateifehler → `current` unverändert (Hinweis bleibt) mit Fehlertext. Nie ein Port-Aufruf, auch nicht `read`.
- **Anzeige nach Fehlern** (`known` ist immer der nachgelesene Windows-Zustand, Wunsch = gespeicherter Stand):

| Fall | Wunsch | Registry | Checkbox (Windows-Zustand) | Hinweis | Fehlertext |
|---|---|---|---|---|---|
| Lesen vor der Änderung schlägt fehl | unverändert | unverändert | aus (`false`) | keiner | `Autostart nicht lesbar: {e}` |
| `saved()` schlägt fehl | unverändert | unverändert | nachgelesen | aus Wunsch und nachgelesenem Zustand | ja |
| `write` schlägt fehl | unverändert | ggf. teilweise, daher nachgelesen | nachgelesen | aus Wunsch und nachgelesenem Zustand | ja |
| Datei schlägt fehl, `restore` gelingt | unverändert | wie vorher (nur der Run-Wert wird zurückgeschrieben, ein von `enable_startup_approved` gelöschtes Task-Manager-Flag nicht, `platform.rs:253-271` gegen `:333-344`; vorbestehende Lücke, die Nachlese zeigt den wirklichen Zustand) | nachgelesen | aus Wunsch und Zustand | ja |
| Datei schlägt fehl, `restore` schlägt fehl | unverändert | neu geschrieben | nachgelesen (kann von Wunsch abweichen) | aus Wunsch und Zustand | ja, mit `Autostart-Rücknahme fehlgeschlagen: {e}` |
| Nachlesen schlägt fehl | wie ohne diesen Fehler | unbekannt | aus (`false`) | keiner | zusätzlich `Autostart nicht lesbar: {e}` |
| gesperrte Datei | unverändert | unverändert | wie vorher | keiner (Wunsch unlesbar) | `Speichern gesperrt: …` |

- [ ] **Step 1: Failing tests schreiben.** Helfer und Tests in `settings_worker.rs` (`mod tests`; die zwei bestehenden Tests `corrupt_bytes_survive_autosave_until_explicit_reset` und `damaged_config_requires_explicit_reset` bleiben unverändert):

```rust
use crate::autostart::{fake::{Call, FakePort}, Notice};
use crate::platform::AutostartState as S;
const WISH: &str = r#"{"autostart":true}"#;
fn start(file: Option<&str>, state: S) -> (Core<FakePort>, Snapshot, FakePort, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    if let Some(text) = file { std::fs::write(&path, text).unwrap(); }
    let port = FakePort::new(state);
    let (core, first) = Core::load(Ok(path), port.clone());
    (core, first, port, dir)
}
fn disk(dir: &tempfile::TempDir) -> Config { config::load(&dir.path().join("settings.json")).unwrap() }
fn break_saving(dir: &tempfile::TempDir) {
    let p = dir.path().join("settings.json");
    let _ = std::fs::remove_file(&p);
    std::fs::create_dir(&p).unwrap(); // rename onto a directory fails: every file save errors
}
fn save(accent: Accent, autostart: bool) -> Command {
    Command::Save(Config { accent, autostart, ..Config::default() })
}
```

Tests (alle nutzen nur `FakePort`; `use crate::config::Accent;` ergänzen):

```rust
#[test]
fn load_keeps_the_wish_and_reads_windows_state_without_writing() {
    for (state, notice, shown) in [
        (S::Missing, Notice::EntryMissing, false),
        (S::OtherCommand, Notice::OtherCommand, false),
        (S::DisabledInTaskManager, Notice::DisabledInTaskManager, false),
        (S::Active, Notice::None, true),
    ] {
        let (_, first, port, dir) = start(Some(WISH), state);
        assert_eq!((first.notice, first.config.autostart, first.blocked), (notice, shown, false));
        assert_eq!(port.calls(), [Call::Read], "{state:?}");
        assert!(disk(&dir).autostart, "{state:?}");
    }
    let (_, first, ..) = start(Some(r#"{"autostart":false}"#), S::Missing);
    assert_eq!(first.notice, Notice::None);
    let (_, first, ..) = start(None, S::Missing);
    assert_eq!(first.notice, Notice::None);
}
#[test]
fn unreadable_registry_at_load_keeps_the_wish() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), WISH).unwrap();
    let port = FakePort::new(S::Active);
    port.fail_read(true);
    let (mut core, first) = Core::load(Ok(dir.path().join("settings.json")), port.clone());
    assert!(first.error.contains("Autostart nicht lesbar"), "{}", first.error);
    assert_eq!((first.notice, first.config.autostart), (Notice::None, false));
    core.handle(save(Accent::Green, false));
    let saved = disk(&dir);
    assert!(saved.autostart && saved.accent == Accent::Green, "wish survives a save");
    assert!(port.writes().is_empty());
}
#[test]
fn blocked_file_stops_every_registry_action() {
    let (mut core, first, port, dir) = start(Some("damaged"), S::Missing);
    assert!(first.blocked && first.notice == Notice::None);
    for cmd in [Command::SetAutostart(true), Command::SetAutostart(false), Command::DismissAutostartNotice, save(Accent::Red, true)] {
        let s = core.handle(cmd);
        assert!(s.blocked && s.error.contains("Speichern gesperrt"), "{}", s.error);
    }
    assert_eq!(port.calls(), [Call::Read], "only the read at load");
    assert_eq!(std::fs::read(dir.path().join("settings.json")).unwrap(), b"damaged");
}
#[test]
fn save_of_other_settings_keeps_wish_registry_and_notice() {
    let (mut core, _, port, dir) = start(Some(WISH), S::Missing);
    let s = core.handle(Command::Save(Config { accent: Accent::Green, search_enabled: false, autostart: false, ..Config::default() }));
    let d = disk(&dir);
    assert!(d.autostart && d.accent == Accent::Green && !d.search_enabled);
    assert_eq!((s.notice, s.config.autostart, s.error.as_str()), (Notice::EntryMissing, false, ""));
    assert_eq!(port.calls(), [Call::Read]);
}
#[test]
fn stale_save_after_reactivate_does_not_undo_it() {
    let (mut core, _, port, dir) = start(Some(WISH), S::Missing);
    core.handle(Command::SetAutostart(true));
    let s = core.handle(save(Accent::Blue, false)); // sent before the click, UI value was false
    assert!(disk(&dir).autostart && s.config.autostart && s.notice == Notice::None);
    assert_eq!((port.state(), port.writes()), (S::Active, vec![true]));
}
#[test]
fn save_queued_before_reactivate_is_harmless() {
    let (mut core, _, port, dir) = start(Some(WISH), S::OtherCommand);
    core.handle(save(Accent::Blue, false));
    let s = core.handle(Command::SetAutostart(true));
    assert!(disk(&dir).autostart && s.config.autostart);
    assert_eq!(port.writes(), [true], "foreign value replaced only by the click");
}
#[test]
fn stale_save_with_outdated_value_is_not_a_toggle() {
    let (mut core, _, port, dir) = start(Some(WISH), S::Active);
    core.handle(save(Accent::Blue, false));
    assert!(disk(&dir).autostart);
    let (mut core, _, port2, dir2) = start(Some(r#"{"autostart":false}"#), S::Missing);
    core.handle(save(Accent::Blue, true));
    assert!(!disk(&dir2).autostart);
    assert!(port.writes().is_empty() && port2.writes().is_empty());
}
#[test]
fn dismiss_and_stale_save_in_both_orders() {
    for dismiss_first in [true, false] {
        let (mut core, _, port, dir) = start(Some(WISH), S::OtherCommand);
        if dismiss_first {
            core.handle(Command::DismissAutostartNotice);
            core.handle(save(Accent::Blue, true));
        } else {
            core.handle(save(Accent::Blue, true));
            core.handle(Command::DismissAutostartNotice);
        }
        assert!(!disk(&dir).autostart, "dismiss_first={dismiss_first}");
        assert_eq!((port.state(), port.calls()), (S::OtherCommand, vec![Call::Read]), "registry untouched");
    }
}
#[test]
fn dismiss_without_notice_is_a_noop_and_failure_keeps_the_notice() {
    let (mut core, _, _, dir) = start(Some(WISH), S::Active);
    core.handle(Command::DismissAutostartNotice);
    assert!(disk(&dir).autostart, "stale click after reactivate");
    let (mut core, _, port, dir) = start(Some(WISH), S::Missing);
    break_saving(&dir);
    let s = core.handle(Command::DismissAutostartNotice);
    assert_eq!(s.notice, Notice::EntryMissing);
    assert!(s.error.contains("gespeichert") && port.calls() == [Call::Read]);
}
#[test]
fn reactivate_replaces_foreign_value_and_lifts_task_manager_block() {
    for state in [S::OtherCommand, S::DisabledInTaskManager, S::Missing] {
        let (mut core, _, port, dir) = start(Some(WISH), state);
        let s = core.handle(Command::SetAutostart(true));
        assert_eq!((s.notice, s.config.autostart, s.error.as_str()), (Notice::None, true, ""), "{state:?}");
        assert!(disk(&dir).autostart);
        assert_eq!((port.state(), port.writes()), (S::Active, vec![true]));
    }
}
#[test]
fn reactivate_write_failure_keeps_wish_and_notice() {
    let (mut core, _, port, dir) = start(Some(WISH), S::Missing);
    port.fail_write(true);
    let s = core.handle(Command::SetAutostart(true));
    assert!(!s.error.is_empty());
    assert_eq!((s.notice, s.config.autostart), (Notice::EntryMissing, false));
    assert!(disk(&dir).autostart && !port.calls().contains(&Call::Restore));
}
#[test]
fn file_failure_rolls_the_registry_back() {
    let (mut core, _, port, dir) = start(Some(WISH), S::Missing);
    break_saving(&dir);
    let s = core.handle(Command::SetAutostart(true));
    assert!(s.error.contains("gespeichert"), "{}", s.error);
    assert_eq!((port.state(), s.notice, s.config.autostart), (S::Missing, Notice::EntryMissing, false));
    assert_eq!(port.calls().iter().filter(|c| **c == Call::Restore).count(), 1);
}
#[test]
fn failed_rollback_shows_the_real_windows_state() {
    let (mut core, _, port, dir) = start(Some(r#"{"autostart":false}"#), S::Missing);
    break_saving(&dir);
    port.fail_restore(true);
    let s = core.handle(Command::SetAutostart(true));
    assert!(s.error.contains("Autostart-Rücknahme fehlgeschlagen"), "{}", s.error);
    assert!(s.config.autostart, "Windows says active although the wish stayed off");
    assert_eq!(s.notice, Notice::None);
}
#[test]
fn unreadable_state_after_write_shows_off_with_error() {
    let (mut core, _, port, dir) = start(Some(WISH), S::Missing);
    port.fail_reads_after(1); // the read before the change works, the one after it fails
    let s = core.handle(Command::SetAutostart(true));
    assert!(s.error.contains("Autostart nicht lesbar"), "{}", s.error);
    assert_eq!((s.config.autostart, s.notice), (false, Notice::None));
    assert!(disk(&dir).autostart, "wish saved");
}
#[test]
fn turning_off_changes_only_an_active_entry() {
    let (mut core, _, port, dir) = start(Some(WISH), S::Active);
    core.handle(Command::SetAutostart(false));
    assert_eq!((port.state(), port.writes(), disk(&dir).autostart), (S::Missing, vec![false], false));
    for state in [S::Missing, S::OtherCommand, S::DisabledInTaskManager] {
        let (mut core, _, port, dir) = start(Some(WISH), state);
        let s = core.handle(Command::SetAutostart(false));
        assert!(port.writes().is_empty() && !disk(&dir).autostart && s.notice == Notice::None, "{state:?}");
        assert_eq!(port.state(), state, "foreign or disabled entry stays");
    }
    let (mut core, _, port, dir) = start(Some(WISH), S::Active);
    break_saving(&dir);
    let s = core.handle(Command::SetAutostart(false));
    assert_eq!((port.state(), s.config.autostart), (S::Active, true), "rolled back");
}
#[test]
fn turning_on_an_active_entry_writes_nothing() {
    let (mut core, _, port, dir) = start(Some(r#"{"autostart":false}"#), S::Active);
    core.handle(Command::SetAutostart(true));
    assert!(disk(&dir).autostart && port.writes().is_empty());
}
#[test]
fn toggle_uses_the_current_state_not_the_one_from_startup() {
    let (mut core, _, port, dir) = start(Some(WISH), S::Active);
    port.set_state(S::OtherCommand);
    let s = core.handle(Command::SetAutostart(false));
    assert!(port.writes().is_empty() && !disk(&dir).autostart && !s.config.autostart);
    assert_eq!(port.state(), S::OtherCommand, "a foreign entry is never deleted");
    let (mut core, _, port, _dir) = start(Some(WISH), S::Active);
    port.set_state(S::Missing);
    let s = core.handle(Command::SetAutostart(true));
    assert_eq!((port.state(), port.writes(), s.config.autostart), (S::Active, vec![true], true));
}
#[test]
fn toggle_with_unreadable_registry_changes_nothing() {
    for (wish, enabled) in [(true, false), (false, true)] {
        let (mut core, _, port, dir) = start(Some(&format!(r#"{{"autostart":{wish}}}"#)), S::Active);
        port.fail_read(true);
        let s = core.handle(Command::SetAutostart(enabled));
        assert!(s.error.contains("Autostart nicht lesbar"), "{}", s.error);
        assert_eq!((disk(&dir).autostart, port.state()), (wish, S::Active));
        assert_eq!(port.calls(), [Call::Read, Call::Read], "no saved, write or restore");
    }
}
#[test]
fn reset_of_readable_file_keeps_wish_and_registry_and_enables_nexsearch() {
    let (mut core, _, port, dir) = start(Some(r#"{"autostart":true,"accent":"green","search_enabled":false}"#), S::Missing);
    let s = core.handle(Command::Reset);
    let d = disk(&dir);
    assert!(d.autostart && d.accent == Accent::Blue && d.search_enabled);
    assert_eq!((s.notice, port.calls()), (Notice::EntryMissing, vec![Call::Read]));
}
#[test]
fn reset_of_unreadable_file_adopts_windows_state() {
    for (state, wish) in [(S::Active, true), (S::Missing, false), (S::OtherCommand, false)] {
        let (mut core, first, port, dir) = start(Some("damaged"), state);
        assert!(first.blocked);
        let s = core.handle(Command::Reset);
        assert!(!s.blocked && s.error.is_empty(), "{}", s.error);
        assert_eq!(disk(&dir).autostart, wish, "{state:?}");
        assert_eq!(port.calls(), [Call::Read], "registry untouched");
    }
}
#[test]
fn each_command_is_answered_by_exactly_one_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "damaged").unwrap();
    let (tx, rx, worker) = spawn_with(move || Ok(path), FakePort::new(S::Missing));
    let timeout = std::time::Duration::from_secs(3);
    assert!(rx.recv_timeout(timeout).unwrap().blocked);
    for cmd in [Command::SetAutostart(true), save(Accent::Blue, false), Command::DismissAutostartNotice, Command::Reset, Command::SetAutostart(true), Command::DismissAutostartNotice] {
        tx.send(cmd).unwrap();
    }
    for _ in 0..6 { rx.recv_timeout(timeout).unwrap(); }
    tx.send(Command::Shutdown).unwrap();
    assert!(worker.join().unwrap().is_ok());
    assert!(rx.try_recv().is_err(), "no surplus snapshot");
}
#[test]
fn shutdown_ack_reports_queued_persistence_failure() {
    let dir = tempfile::tempdir().unwrap();
    let blocked_parent = dir.path().join("blocked");
    let path = blocked_parent.join("settings.json");
    let (tx, rx, worker) = spawn_with(move || Ok(path), FakePort::new(S::Missing));
    let initial = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
    std::fs::write(&blocked_parent, b"parent is a file").unwrap();
    tx.send(Command::Save(initial.config)).unwrap();
    tx.send(Command::Shutdown).unwrap();
    assert!(worker.join().unwrap().is_err(), "shutdown must acknowledge queued save failure even without UI polling");
}
```

(`each_command_is_answered…`: `Reset` hebt die Sperre auf, danach läuft `SetAutostart(true)` mit `FakePort` im Zustand `Missing` normal durch; der Test prüft nur die Anzahl.)

- [ ] **Step 2: Rot bestätigen**

Run: `Invoke-NexCargo test -j 2 --locked -p nexpanel --lib settings_worker --no-run`
Expected: `error[E0599]` (`no variant named SetAutostart`/`DismissAutostartNotice`), `E0433` (`Core`, `spawn_with` nicht gefunden), `E0609` (`no field notice on type Snapshot`).

- [ ] **Step 3: Umsetzen.** `Core` nach den Entscheidungen oben; `spawn_with` erzeugt Kanäle und Thread, ruft `Core::load` im Thread (`path()` wird dort aufgelöst, wie `:33`), sendet den ersten Snapshot und führt `handle` je Befehl aus; `last_failure` wie bisher je Befehl (nicht-leerer Fehler, auch bei Sperre); `Shutdown` beendet die Schleife (`:60`, `:130`). `Snapshot` wird aus `current`, `known`, `blocked` und dem Fehlertext gebaut (`config.autostart = known == Ok(Active)`). Danach `platform::read_autostart` entfernen und `main.rs:457` auf `platform::read_autostart_state()` ändern. `spawn()` ruft `spawn_with(config::default_path, SystemAutostart)`. Der Doc-Kommentar an `Config.autostart` (`config.rs:192`) wird angepasst.
- [ ] **Step 4: Grün bestätigen**

Run: `LIB settings_worker` — Expected: ok, 24 Tests (22 neue bzw. umgebaute, dazu die unveränderten `corrupt_bytes_survive_autosave_until_explicit_reset` und `damaged_config_requires_explicit_reset`) plus `outstanding_tests`, alle ohne echte Registry.
Run: `Select-String -Path apps\desktop\src\settings_worker.rs -Pattern 'platform::'` — Expected: keine Treffer (nur `SystemAutostart` in `spawn`, in `autostart.rs`).
Run: `Invoke-NexCargo test -j 2 --locked -p nexpanel --no-run` — Expected: `Finished` (Binary kompiliert).
Zwischenstand, bewusst: Bis Task 5 sendet die UI Autostart-Wechsel noch über `Save`, das Feld wird ignoriert; die Checkbox ändert die Registry erst nach Task 5. Der Branch wird nicht zwischendurch ausgeliefert.
- [ ] **Step 5: Commit**

```powershell
Invoke-NexCargo fmt --all
git add apps/desktop/src/settings_worker.rs apps/desktop/src/platform.rs apps/desktop/src/main.rs apps/desktop/src/config.rs
git commit -m @'
feat(autostart): keep stored wish apart from Windows state in settings worker

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
'@
```

---

### Task 5: Autostart-Hinweis und Aktionen in der UI (Teil 2, Verdrahtung)

**Files:**
- Modify: `apps/desktop/ui/main.slint`: Properties/Callbacks bei `:102` und `:163-167`; Checkbox `:304`; Hinweisblock direkt darunter in der ersten Karte (`:287-305`)
- Modify: `apps/desktop/src/main.rs`: `app_command` `ToggleAutostart` (`:651-656`), neue Callbacks nach `on_reset_settings` (`:897-905`), Snapshot-Anwendung (`:1161-1175`); Tests in `mod tests`
- Modify: `docs/testing.md`: M9 (`:38`) und neue Zeilen darunter

**Interfaces:**
- Consumes: `Command::{SetAutostart(bool), DismissAutostartNotice}`, `Snapshot.notice: Notice` (`Notice::code()`: 0 keiner, 1 Eintrag fehlt, 2 anderer Befehl, 3 im Task-Manager deaktiviert) aus Task 3/4; `send_settings` aus Task 2.
- Produces (Slint): `in property<int> autostart-notice:0;`, `callback autostart-changed(bool);`, `callback reactivate-autostart();`, `callback dismiss-autostart-notice();`.

**Entscheidungen:**
- Checkbox, Tray und NexSearch schicken `SetAutostart(neuer Wert)`; `Save` trägt Autostart nicht mehr. Die Checkbox wird aus demselben Grund wie in Task 2 mit `checked<=>root.autostart` gebunden und ruft in `toggled` nur `root.autostart-changed(self.checked)`; der nächste aktuelle Snapshot setzt sie auf den Windows-Zustand zurück (auch nach Ablehnung oder Fehler). Tray und NexSearch (`app_command`, `:651-656`): `let v = !app.get_autostart(); app.set_autostart(v); send_settings(Command::SetAutostart(v));` weiter nur wenn `settings_ready`.
- „Wieder aktivieren“ sendet `SetAutostart(true)` ohne die Property selbst zu setzen: der Hinweis verschwindet erst, wenn der Snapshot `Notice::None` meldet, also nach Erfolg. „Nicht mehr anzeigen“ sendet `DismissAutostartNotice`. Beide ignoriert die Closure im Capture-Modus und vor `settings_ready`.
- UI-Texte (exakt wie in der Spec): Code 1 „Autostart war aktiviert, aber der Windows-Eintrag fehlt.“; Code 2 „Der Autostart-Eintrag gehört nicht zu dieser NexPanel-Version oder wurde geändert. ‚Wieder aktivieren‘ ersetzt ihn.“; Code 3 „Autostart ist im Task-Manager deaktiviert. Dort kannst du ihn wieder aktivieren.“ Schaltflächen „Wieder aktivieren“ (nur Code 1 und 2) und „Nicht mehr anzeigen“ (alle drei). „Registry nicht lesbar“ bleibt die bisherige Fehlerzeile `settings-error` ohne Schaltflächen.
- Layout: direkt unter der Autostart-Checkbox in derselben Karte, Hinweis wie `settings-error` in `#ffbc91`, Schaltflächen mit `std-widgets` `Button` (wie „Einstellungen zurücksetzen“ `:329`), weil `ActionButton` nur ein `TouchArea` ist und keinen Tastaturfokus hat. Zustände: **wird geladen** (`!settings-ready`) hat `autostart-notice == 0`, also nichts sichtbar; die Schaltflächen sind zusätzlich `enabled:root.settings-ready`. **Aus** (kein Hinweis): Block fehlt. Tastatur: Tab erreicht Checkbox, dann die Schaltflächen, Leertaste/Enter löst aus.

```slint
 if root.autostart-notice!=0: VerticalLayout{spacing:6px;
  Hint{text:root.autostart-notice==1?@tr("Autostart war aktiviert, aber der Windows-Eintrag fehlt."):root.autostart-notice==2?@tr("Der Autostart-Eintrag gehört nicht zu dieser NexPanel-Version oder wurde geändert. ‚Wieder aktivieren‘ ersetzt ihn."):@tr("Autostart ist im Task-Manager deaktiviert. Dort kannst du ihn wieder aktivieren.");color:#ffbc91;font-size:11px;}
  HorizontalLayout{spacing:8px;
   if root.autostart-notice!=3: Button{text:@tr("Wieder aktivieren");enabled:root.settings-ready;clicked=>{root.reactivate-autostart();}}
   Button{text:@tr("Nicht mehr anzeigen");enabled:root.settings-ready;clicked=>{root.dismiss-autostart-notice();}}
  }}
```

- [ ] **Step 1: Failing tests schreiben** (`main.rs`, `mod tests`)

```rust
#[test]
fn autostart_notice_texts_and_actions_match_the_spec() {
    let ui: String = include_str!("../ui/main.slint").split_whitespace().collect();
    let squash = |s: &str| s.split_whitespace().collect::<String>();
    for text in [
        "Autostart war aktiviert, aber der Windows-Eintrag fehlt.",
        "Der Autostart-Eintrag gehört nicht zu dieser NexPanel-Version oder wurde geändert. ‚Wieder aktivieren‘ ersetzt ihn.",
        "Autostart ist im Task-Manager deaktiviert. Dort kannst du ihn wieder aktivieren.",
        "Wieder aktivieren",
        "Nicht mehr anzeigen",
    ] {
        assert!(ui.contains(&squash(text)), "{text}");
    }
    assert!(ui.contains("ifroot.autostart-notice!=3:Button{"), "no reactivate while Task Manager blocks");
    assert!(ui.contains("checked<=>root.autostart;enabled:root.settings-ready;toggled=>{root.autostart-changed(self.checked);}"));
    assert!(!ui.contains("toggled=>{root.autostart=self.checked;root.save-settings();}"), "Save no longer carries autostart");
}
```

- [ ] **Step 2: Rot bestätigen**

Run: `BIN autostart_notice`
Expected: Test kompiliert, schlägt fehl mit `panicked` beim ersten Text (Hinweis fehlt im Slint-Quelltext).

- [ ] **Step 3: Slint und Rust umsetzen** nach den Entscheidungen. In der Snapshot-Anwendung (`main.rs:1161-1175`): `a.set_autostart_notice(s.notice.code());` neben `set_settings_error`. Callbacks `on_autostart_changed`, `on_reactivate_autostart`, `on_dismiss_autostart_notice` über `send_settings`.
- [ ] **Step 4: Grün bestätigen**

Run: `BIN` — Expected: alle Binary-Tests ok, darunter `autostart_notice_texts_and_actions_match_the_spec`, `tab_constants_match_slint`, `panel_size_is_fixed_in_slint`.
Run: `LIB` — Expected: alle Lib-Tests ok.
Run: `Invoke-NexCargo clippy -j 2 --locked -p nexpanel --all-targets '--' -D warnings` — Expected: `Finished`, keine Warnung.
Was nur von Hand prüfbar ist (kein Fenster/Registry in Tests): Aussehen und Tastaturbedienung des Hinweisblocks, dass der Hinweis erst nach Erfolg verschwindet, das reale Registry-Verhalten, der Neustart des PCs. Die Worker-Logik dahinter ist in Task 4 vollständig mit dem Fake getestet.
- [ ] **Step 5: `docs/testing.md`.** M9 (`:38`) ändert sich zu: Aktion „Run-Wert „NexPanel“ auf alten/falschen Pfad setzen (Testprofil), Einstellungen öffnen“, Erwartung „Checkbox und Tray-Häkchen aus; Hinweis „Der Autostart-Eintrag gehört nicht zu dieser NexPanel-Version …“ mit „Wieder aktivieren“ und „Nicht mehr anzeigen“; Registry nach dem Laden unverändert; „Wieder aktivieren“ schreibt den aktuellen Pfad, Hinweis weg“. Neue Zeilen M9a bis M9f in derselben Tabelle: M9a Eintrag gelöscht (Hinweis „… Windows-Eintrag fehlt.“, beide Schaltflächen); M9b im Task-Manager deaktiviert (nur „Nicht mehr anzeigen“; Checkbox einschalten hebt die Sperre auf und der Hinweis verschwindet); M9c „Nicht mehr anzeigen“ (`settings.json` `"autostart": false`, Registry unverändert, Hinweis auch nach Neustart weg); M9d anderen Wert speichern, z. B. Akzent wechseln (weder Wunsch noch Registry ändern sich, Hinweis bleibt); M9e „Einstellungen zurücksetzen“ bei sichtbarem Hinweis (Wunsch und Registry unverändert, Hinweis bleibt); M9f PC-Neustart mit aktivem Autostart (App startet im Tray). Direkt unter der Tabelle: „M9 und M9a bis M9f sind **nicht ausgeführt**: Sie ändern die Registry und starten die App. Sie bleiben es, bis der Defender-Vorfall geklärt ist und der Nutzer zugestimmt hat.“ Zeile M4 und S5 bleiben (Verhalten unverändert).
- [ ] **Step 6: Commit**

```powershell
Invoke-NexCargo fmt --all
git add apps/desktop/ui/main.slint apps/desktop/src/main.rs docs/testing.md
git commit -m @'
feat(autostart): notice with re-enable and dismiss actions

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
'@
```

---

### Task 6: Gesamtprüfung wie in `ci.yml`

**Files:** keine Änderungen vorgesehen (nur, falls `fmt` etwas findet: ein Commit `style: cargo fmt`). Reihenfolge und Flags entsprechen `.github/workflows/ci.yml:19-27`; Release-Build und Paketierung (`:28-34`) entfallen bewusst.

**Interfaces:** Consumes den Stand nach Task 5.

- [ ] **Step 1: Format**

Run: `Invoke-NexCargo fmt --all '--' --check`
Expected: keine Ausgabe, Exitcode 0 (`$LASTEXITCODE`).

- [ ] **Step 2: Check**

Run: `Invoke-NexCargo check -j 2 --workspace --locked`
Expected: `Finished`, keine Warnungen.

- [ ] **Step 3: Clippy**

Run: `Invoke-NexCargo clippy -j 2 --workspace --all-targets --locked '--' -D warnings`
Expected: `Finished`, keine Warnungen. Treffer in neuen Dateien (`hotkey_sync.rs`, `autostart.rs`, `settings_worker.rs`) werden dort behoben, nicht mit `#[allow]` ausgeblendet.

- [ ] **Step 4: Tests**

Run: `Invoke-NexCargo test -j 2 --workspace --locked`
Expected: `test result: ok.` für Lib, Binary und `spikes/ddc`, `0 failed`. Die `#[ignore]`-Netzwerktests laufen nicht mit.

- [ ] **Step 5: Keine Reste prüfen**

Run: `git status --short; git log --oneline main..HEAD`
Expected: sauberer Arbeitsbaum; Commits (neu nach alt): Task 5, 4, 3, 2, 1 und `docs: add spec and plan …`. `Cargo.toml` und `Cargo.lock` unverändert (`git diff main --stat -- Cargo.toml Cargo.lock apps/desktop/Cargo.toml` leer).
Kein Push, kein PR, kein Merge, kein Release.

---

## Self-Review (durchgeführt)

1. **Spec-Abdeckung:** Teil 1: Schalter/Oberfläche (Task 2), Aus/Ein/Start mit Aus/Konflikt/Fallback/Meldungsregeln (Task 1 und 2), Kürzel und Position bleiben (Config unverändert), Speichern fehlgeschlagen und Zurücksetzen (Task 1 `decide`, Task 4 `reset_*`), alte/ungültige Werte (Task 1 `switch_tests`), `config_from`/`apply_config` (Task 1), `SearchController::close` (Task 2), Handler-Prüfung (Task 2), Tests Automatisch/Hand (Task 1/2). Teil 2: Zustände und Hinweise (Task 3 und 5), Laden ändert nichts (Task 4 `load_*`), Speichern/Zurücksetzen (Task 4), „Wieder aktivieren“/„Nicht mehr anzeigen“ (Task 4/5), Checkbox/Tray/NexSearch als Entscheidung (Task 5), unlesbare Datei (Task 4), Port (Task 3), Handtests M9 (Task 5). Eine Log-Zeile „einmal pro Start“ ist nur durch Code-Review und Handtest M9a/M9 prüfbar, nicht automatisch.
2. **Step-Scan:** Rümpfe stehen nur dort, wo Signatur und Test eine echte Wahl lassen (Entscheidungstabellen für `decide`, `sync`, `Core`); Task 4/5 beschreiben Verhalten statt Code.
3. **Typkonsistenz:** `Want`, `HotkeyControl::sync`, `SyncEffect`, `Outstanding::{sent, arrived}`, `send_settings`, `Command::{SetAutostart, DismissAutostartNotice}`, `Snapshot.notice`, `Notice::code`, `AutostartPort`, `FakePort`/`Call`, `AutostartState` heißen in allen Tasks gleich. Das Feld `Config.autostart` bedeutet im Worker den Wunsch und im Snapshot den Windows-Zustand (so dokumentiert in Task 4).
4. **Review Focus:** jede Zeile hat ihren Test (siehe oben).
5. **Proportion:** Tests sind Code, Rümpfe nicht; Teil 2 ist der größere Teil, weil die Spec dort die meisten Fälle verlangt.
