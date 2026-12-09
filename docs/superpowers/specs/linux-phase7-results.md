# Linux Phase 7 (Display): Ergebnis

Stand: 2026-12-09, Branch `feat/linux-phase7-display` (Basis `23e172b`). Gehört zu
`2026-12-08-linux-support-analysis.md`, Abschnitt 3.6, Phase 7.

## Umfang

- **7.1 Backlight:** umgesetzt (lesen per sysfs, schreiben per logind, Fallback sysfs).
- **7.2 DDC/CI externer Monitore:** nicht in v1 (Entscheidung 4). Externe Monitore erscheinen nicht.
- **7.3 Hotplug:** nicht in v1 (Entscheidung 4). `DisplayCommand::TopologyChanged` wird unter Linux nie
  gesendet; der Sicherheits-Poll des Workers (30 s sichtbar, 60 s verborgen) liest die Werte neu.

## Umsetzung

- `services/display/backlight.rs`: reine Logik, auf allen Systemen getestet (`cfg(any(target_os = "linux",
  test))`). Verzeichnis ist Parameter, Tests nutzen ein Fake-sysfs in `tempfile::tempdir()`; es wird nie
  `/sys` gelesen oder eine echte Helligkeit geändert.
  - Auswahl: `type` `firmware` vor `platform` vor `raw`, gleiche Art nach Name (unabhängig von der
    Verzeichnisreihenfolge). Fehlender oder unbekannter `type` zählt als `raw`. Geräte mit `max_brightness`
    0/unlesbar oder ohne lesbaren Wert werden übersprungen. Es wird genau **ein** Gerät angezeigt (ein
    Panel), die übrigen sind Duplikate derselben Hardware (z. B. `intel_backlight` neben `acpi_video0`).
  - Lesen: `actual_brightness` (Hardwarewert), Fallback `brightness`, auf `max_brightness` begrenzt.
  - Prozent <-> Rohwert über die vorhandenen `native_value`/`percentage` (Bereich `0..=max`). Rohwert
    nie 0 (0 % schreibt die kleinste Stufe, viele Panels werden bei 0 schwarz).
  - `write_raw`: logind zuerst, sysfs nur wenn logind fehlschlägt; beide Fehlertexte werden gemeldet.
  - Sysfs-Schreiben öffnet die vorhandene Datei (`write`, `truncate`, kein `create`).
- `services/display/linux.rs`: `Backend` mit `new/discover/refresh/write` wie Windows und Stub.
  logind: `zbus::blocking`, Systembus, `org.freedesktop.login1`, `/org/freedesktop/login1/session/auto`,
  `Session.SetBrightness("backlight", name, raw)`. Die Verbindung wird beim ersten Schreiben geöffnet und nach
  einem Fehler verworfen. Ein Gerät = eine Zeile `Interner Bildschirm (<name>)`, Id `backlight:<name>`.
  Ohne Gerät: leere Liste und Status "Kein Backlight gefunden: unter Linux sind nur interne
  Laptop-Bildschirme regelbar"; die UI zeigt zusätzlich "Keine Monitore verfügbar". Kein Panic.
  Nach fehlgeschlagenem Schreiben ist die Zeile "nicht regelbar" mit dem Fehlertext, der Worker
  entdeckt nach 2 s neu (wie unter Windows).
- `services/display/mod.rs`: `native` wählt `linux.rs`; `stub.rs` nur noch für Systeme ohne Windows und
  Linux. `Probe`, `choose_probe`, `retry`, `probe_status`, `write_with_fallback`, `identity` (nur Windows-DDC
  und WMI) tragen einzeln `#[cfg_attr(not(windows), allow(dead_code))]`.
- `services/mod.rs`: das `allow(dead_code)` auf `pub mod display` ist entfernt (Kommentar dort durch
  einen zutreffenden ersetzt, `audio` unberührt).
- `platform/mod.rs`: `UiStrings::LINUX.brightness_hint` nennt kein DDC/CI mehr.

## Prüfung

- Windows: `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test -p nexpanel`: 473 + 15 Tests grün (vorher 457 + 15; 16 neue Tests in `backlight.rs`).
- Linux (Cross, pkg-config-Stub): `cargo clippy --all-targets --target x86_64-unknown-linux-gnu -p nexpanel
  -- -D warnings` sauber. Die Linux-Tests laufen nur im CI-Job `desktop-linux`, lokal nicht ausgeführt.
- Neue Abhängigkeiten: keine (zbus und tempfile waren schon direkt gelistet).
- Gemeinsame Dateien: `Cargo.toml`, `Cargo.lock`, CI und `main.rs` unverändert.

## Hinweise für Phase 9 (Packaging)

- Im normalen Login (logind, aktive Sitzung) braucht das Schreiben **keine** Regel. Ohne logind oder
  außerhalb einer Sitzung (SSH, Container, manche Wayland-Kiosk-Setups) schlägt `SetBrightness` fehl, dann
  greift nur der sysfs-Fallback. Optionale udev-Regel (nicht angelegt, nur Vorschlag; Gruppe `video`
  muss der Nutzer angehören, `.deb` könnte sie unter `/usr/lib/udev/rules.d/` mitliefern):
  ```
  ACTION=="add", SUBSYSTEM=="backlight", RUN+="/bin/chgrp video $sys$devpath/brightness", RUN+="/bin/chmod g+w $sys$devpath/brightness"
  ```
  Empfehlung: nicht mitliefern, solange logind funktioniert (Ubuntu 24.04, Fedora, Arch).
- Flatpak/Snap (nicht v1): logind-Aufruf braucht Zugriff auf den Systembus.
- `docs/setup.md`: erwähnen, dass nur interne Panels regelbar sind und externe Monitore (DDC/CI,
  `i2c-dev`, Gruppe `i2c`) später folgen.

## Offene Punkte und Handtests

1. `session/auto` löst logind auf die Sitzung des Aufrufers auf (systemd >= 243, Ubuntu 24.04 hat 255);
   ungeprüft auf echter Hardware.
2. Der Schreibaufruf blockiert den Worker, bis logind antwortet (kein eigenes Zeitlimit). Nur der
   Display-Worker hängt, nicht die UI.
3. Bei Rohwerten mit sehr kleiner Spanne (z. B. `max_brightness` 7) hat der Regler nur wenige Stufen.
4. Mehrere Panels (Hybrid-Laptops mit zwei Backlight-Geräten verschiedener Hardware) zeigen nur das
   bevorzugte.
5. Ohne Hotplug erscheint ein später auftauchendes Backlight (selten) erst nach "Aktualisieren" oder dem
   nächsten Poll, solange kein Gerät da ist (`refresh` schaut dann bei jedem lesenden Lauf nach).
6. Handtest Ubuntu 24.04 Laptop (GNOME/X11): Display-Tab zeigt "Interner Bildschirm (intel_backlight)"
   (oder `amdgpu_bl*`/`nvidia_wmi_ec_backlight`), Regler stimmt mit der Tastenhelligkeit überein, Ziehen ändert
   die Helligkeit ohne `sudo`; Helligkeit mit Tasten ändern, Tab neu öffnen: Wert folgt. Auf einem Desktop
   ohne Backlight: "Keine Monitore verfügbar" plus Status, kein Absturz. `nexpanel --diagnostics` listet das
   Gerät.
