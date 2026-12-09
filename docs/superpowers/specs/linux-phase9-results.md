# Linux Phase 9 (Packaging und Release): Ergebnis

Stand 2026-12-09, Branch `feat/linux-phase9-packaging` (Basis 23e172b). Bezug: `2026-12-08-linux-support-analysis.md`, Abschnitt 3.6 (9.1 bis 9.3, 9.5 nur "aus") und Entscheidungen 2, 3, 4, 12. Dieses Dokument steht bewusst neben dem Analyse-Dokument, damit die parallelen Phasen 6 und 7 keinen Merge-Konflikt dort erzeugen.

## Was gebaut wurde

| Schritt | Inhalt |
|---|---|
| 9.3 | `apps/desktop/packaging/linux/nexpanel.desktop` (`Exec=nexpanel`, `Icon=nexpanel`, `Categories=Utility;`), Icons: SVG (`icons/hicolor/scalable/apps/nexpanel.svg`) und PNG 16, 32, 48, 64, 128, 256 px. Quelle ist die SVG, `scripts/gen-linux-icons.py` (Pillow, 8-fach überabgetastet) rendert die PNGs. Die SVG ist das Zeichen aus `assets/tray-32.png` auf 32er Raster nachgezeichnet (`--check`: 17 von 1024 Pixeln weichen von der Vorlage ab). `assets/tray-48.png` und `tray-64.png` kommen jetzt aus derselben Quelle statt hochskaliert (Windows nutzt sie ab `SM_CXSMICON` 40 px, nur schärfer). Der Autostart-Eintrag, den die App schreibt, trägt jetzt `Icon=nexpanel` (`platform/xdg_autostart.rs`, Test ergänzt). |
| 9.1 | `scripts/package-linux.sh` (Tarball `nexpanel-<v>-linux-x86_64.tar.gz` plus `.sha256`, reproduzierbar: sortiert, Owner 0, Commit-Zeit), `install.sh`/`uninstall.sh` (pro Benutzer nach `~/.local` oder `--prefix`, `set -eu`, absolute Pfade ohne Zeilenumbruch, `Exec` nach der Desktop-Entry-Spezifikation maskiert wie in `xdg_autostart.rs`, Deinstallation entfernt nur Paketdateien und einen Autostart-Eintrag, der exakt auf diese Installation zeigt), `scripts/test-package-linux.sh` (isoliertes `HOME` mit Leerzeichen, Install, Neu-Install, Uninstall, Einstellungen und fremde Dateien bleiben, Sonderzeichen im Prefix, abgelehnte Eingaben). `[package.metadata.deb]` in `apps/desktop/Cargo.toml`, `packaging/linux/copyright`, `packaging/linux/README.md` (Paket-README). `scripts/gen-third-party-notices.ps1` hat einen optionalen Parameter `-Target` (Standard unverändert Windows); das Linux-Paket nutzt `x86_64-unknown-linux-gnu` (397 statt 299 Crates). |
| 9.2 | `.github/workflows/release.yml`: neuer Job `release-linux` (Ubuntu 22.04, `needs: release`), baut, paketiert, prüft Tarball und `.deb` (Installation per `apt`, `nexpanel --help`), hängt vier Dateien an das Release des Windows-Jobs und ergänzt die Notizen um einen Linux-Abschnitt. Der Windows-Job ist unverändert (nur Zeilen angehängt). `ci.yml`: am Ende neuer Job `package-linux` (Trockenlauf). |
| 9.5 (aus) | Kein Updater unter Linux: `UiStrings.updater` (`true` nur Windows). Linux: kein Update-Worker, keine Prüfung beim Start, die Karte "Updates" in den Einstellungen ist per `Platform.updater-available` ausgeblendet. |

## Entscheidungen

- **Asset-Namen:** `nexpanel-<v>-linux-x86_64.tar.gz`, `nexpanel_<v>-1_amd64.deb`, je `.sha256`. Der Windows-Updater (`update/release.rs`) wählt Release-Anhänge nur über den exakten Namen `nexpanel-<v>-windows-x64.zip` plus `.sha256`; die URL wird aus dem Tag gebaut. Tests in `update/release.rs`: `linux_assets_never_match_the_windows_package`, `a_release_with_only_linux_assets_is_no_update`, `linux_assets_next_to_the_windows_package_change_nothing`. Zusätzlich prüft `apps/desktop/tests/packaging.rs`, dass `package-linux.sh` den Linux-Namen nutzt und kein `windows-x64` enthält.
- **Linux-Job nach dem Windows-Job (`needs`)**, nicht parallel: Es braucht kein `upload-artifact`/`download-artifact` (deren Versions-Pins sind hier nicht verifizierbar), und `gh release upload` findet das Release sicher. Preis: etwa die Dauer des Windows-Jobs länger. Fällt der Windows-Job aus, läuft der Linux-Job nicht.
- **Release-Notizen:** Der Windows-Job schreibt "Nur Windows 11 x64" in den Kopf. Er bleibt unberührt; der Linux-Job hängt einen Abschnitt an, der das einordnet.
- **`depends` (`$auto` + dlopen-Liste):** `$auto` (dpkg-shlibdeps) findet nur gelinkte Bibliotheken (libc6, libfontconfig1, ...). Winit lädt X11/xkbcommon zur Laufzeit (`libx11-6`, `libx11-xcb1`, `libxcb1`, `libxcursor1`, `libxkbcommon0`, `libxkbcommon-x11-0`), sie stehen fest in `depends`. **`libpulse0` ist bereits eingetragen** (Phase 6 erwartet), mit Kommentar. `recommends`: Wayland-Client-Bibliotheken. `suggests`: `pulseaudio-utils` (`paplay` für den Alarm), `zenity | kdialog` (Fehlerdialoge), `gnome-shell-extension-appindicator`. Die dlopen-Liste stammt aus dem Wissen über winit 0.30 und ist **nicht** am gebauten Binary geprüft (der Release-Job gibt `ldd` aus; `strace -e openat` auf Ubuntu 24.04 wäre der Gegenbeweis).
- **Dry-run mit `/bin/true`:** ein echtes ELF, damit `$auto` ohne Release-Build funktioniert; `--no-strip`.
- **Maintainer** `NexPanel contributors <noreply@invalid>` und `copyright` sind Platzhalter, die Lizenz ist weiter offen (`packaging/linux/copyright` sagt das ausdrücklich).
- **Kein `StartupWMClass`/`xdg_app_id`:** das Popup erscheint nicht in der Taskleiste, die App setzt keine App-ID. Falls GNOME das Fenster nicht dem Menü-Eintrag zuordnet, wäre `slint::set_xdg_app_id("nexpanel")` der Hebel (offen, ungeprüft).

## Nur in CI prüfbar (lokal nicht ausgeführt)

Der Host ist Windows. Lokal liefen: die Rust-Tests, die Shell-Skripte unter Git Bash (`sh`, `bash`, `dash`: `test-package-linux.sh` grün mit Stand-in-Binary), `bash -n` für alle Skripte und die aus den Workflows extrahierten `run:`-Blöcke, YAML-Parse beider Workflows, die Attach-Logik mit einer `gh`-Attrappe.

- `cargo deb` selbst (Metadaten-Syntax, `target/release/`-Abbildung im Workspace, `../../dist/...`-Asset, `license-file`, `--output dist/`, Version `^3` von `cargo-deb`): erst der Job `package-linux`.
- `dpkg-shlibdeps`/`$auto`, `dpkg-deb --field Depends`, Installation des `.deb` mit `apt`, `nexpanel --help` auf dem Runner (Bibliotheken des echten Binarys): erst `release-linux`.
- `desktop-file-validate` für `nexpanel.desktop`.
- `gh release upload/view/edit` auf einem **Entwurf** per Tag (gh findet Entwürfe über die Release-Liste; ungeprüft), `actions/checkout@v7.0.1`-Verhalten auf Ubuntu.
- `package-linux.sh` selbst unter echtem Linux (`uname`-Prüfung, `tar --sort`, `strip`): lokal nur mit entschärfter `uname`-Prüfung auf Git-Bash-GNU-tar.
- `tests/packaging.rs` läuft auch auf Linux; die Linux-Rust-Tests insgesamt nur im Job `desktop-linux`.

## Änderungen an gemeinsamen Dateien

- `apps/desktop/src/platform/mod.rs`: Feld `updater` in `UiStrings` (drei Konstanten, zwei Tests), Kommentar zu den Tray-Icon-Größen angepasst.
- `apps/desktop/src/main.rs`: `apply_platform_strings` setzt `updater-available`; Update-Worker nur wenn `platform::UI.updater`.
- `apps/desktop/ui/platform.slint` (neues `updater-available`), `ui/main.slint` (Karte "Updates" bedingt).
- `apps/desktop/src/platform/xdg_autostart.rs`: `Icon=nexpanel`.
- `apps/desktop/assets/tray-48.png`, `tray-64.png` neu gerendert.
- `apps/desktop/Cargo.toml`: `description`, `repository`, `[package.metadata.deb]` am Ende (keine Dependency-Änderung, `Cargo.lock` unverändert).
- `scripts/gen-third-party-notices.ps1`: optionaler `-Target`.
- `.github/workflows/release.yml` (Job angehängt), `.github/workflows/ci.yml` (Job angehängt), `docs/releasing.md` (Abschnitt "Linux-Pakete").

## Offene Merge-Punkte mit Phase 6 und 7

1. **`apps/desktop/Cargo.toml`:** Phase 6/7 ändern `[target.'cfg(target_os = "linux")'.dependencies]` (z. B. `libpulse-binding`); mein Block `[package.metadata.deb]` steht am Dateiende, `description`/`repository` unter `[package]`. Textkonflikt nur, wenn beide an derselben Stelle anhängen; dann beide Blöcke behalten.
2. **`depends`:** Phase 6 fügt `libpulse-binding` hinzu: `libpulse0` steht schon in `depends`. Falls das Binary `libpulse-mainloop-glib` zieht, steht `libpulse-mainloop-glib0` dann auch via `$auto` drin. Prüfen: `dpkg-deb --field ... Depends` im Release-Job. Build-Pakete: `libpulse-dev` muss in die apt-Liste von `desktop-linux` (`ci.yml`, Phase 6) **und** in die von `release-linux` (`release.yml`, hier); der Job `package-linux` baut nichts und braucht sie nicht.
3. **Phase 7 (Backlight, DDC/CI):** schreibt über logind (`SetBrightness`), braucht keine Bibliothek. Für DDC/CI bräuchte ein Paket eine udev-Regel (`/usr/lib/udev/rules.d/60-nexpanel-i2c.rules`, `KERNEL=="i2c-[0-9]*", TAG+="uaccess"`) als zusätzliches Asset und ggf. `i2c-dev` laden; in v1 weggelassen (Entscheidung 4). Kommt sie, in `assets` und in den Tarball (nur systemweit sinnvoll: `install.sh` kann sie nicht ohne root setzen) aufnehmen.
4. **`docs/releasing.md`, `README.md`, `docs/setup.md`:** nur `releasing.md` wurde geändert. Das Paket-README (`packaging/linux/README.md`) nennt Audio (`libpulse0`) und die Grenzen von v1; wenn Phase 6/7 den Funktionsumfang oder die Voraussetzungen ändern, dort nachziehen. `docs/setup.md` (9.4) wurde bewusst nicht angefasst.
5. **`apps/desktop/src/platform/mod.rs`** (`UiStrings`): ändert eine andere Phase dort ein Feld oder einen Test, konfliktet höchstens die Struktur; `updater` ist das letzte Feld jeder Konstante.

## Abweichungen und Hinweise

- Die Analyse nennt `package-linux.sh` im Skript-Ordner und Packaging-Dateien ohne festen Ort; sie liegen unter `apps/desktop/packaging/linux/` (damit `cargo-deb`-Pfade ohne `..` auskommen, außer für die Notices).
- `Cargo.toml` hat Version 0.2.2 (Basis des Branches), `main` ist bei 0.3.0. Die Tests und Skripte lesen die Version, nichts ist fest.
- Der Test `linux_assets_never_match_the_windows_package` nutzt Beispielnamen; die Bindung an die echten Namen sind `tests/packaging.rs` (Tarball) und der Verify-Schritt im Release-Job (`.deb`: genau eine `nexpanel_*_amd64.deb`). Prerelease-Versionen (`1.0.0-rc.1`) werden von `cargo-deb` als `1.0.0~rc.1` benannt; der Workflow nimmt die Datei per Glob.
- Offen aus Phase 1 bis 5 für 9.3: erledigt sind `Icon=` im Autostart und im Menü-Eintrag, die Icon-Quelle und das Banner-Icon (braucht die installierte `.desktop`, also Paket oder `install.sh`; aus `cargo run` heraus bleibt das Banner-Icon generisch). Handtest: Timer ablaufen lassen, Banner zeigt das NexPanel-Icon.
- Handtests unter Linux (**nicht ausgeführt**): (1) Tarball auf Ubuntu 24.04 entpacken, `./install.sh`, Eintrag "NexPanel" im Anwendungsmenü mit Icon, Start; `./uninstall.sh` entfernt ihn, `~/.config/nexpanel/settings.json` bleibt. (2) `.deb` per `sudo apt install ./...`: Menü-Eintrag, Icon (auch in Einstellungen > Anwendungen), `sudo apt remove nexpanel`. (3) Einstellungen: keine Karte "Updates"; Log ohne Update-Prüfung. (4) Autostart einschalten: `~/.config/autostart/nexpanel.desktop` enthält `Icon=nexpanel`, GNOME-Tweaks zeigt das Icon. (5) KDE: Menü-Eintrag unter "Dienstprogramme", Icon scharf in 48/64/128 px.
