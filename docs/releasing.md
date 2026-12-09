# Release-Prozess

Releases entstehen über den Workflow `.github/workflows/release.yml` (Windows, Rust 1.96.1). Er legt standardmäßig einen **Entwurf** (Draft) an; veröffentlicht wird manuell.

## Release erstellen

1. Version in `apps/desktop/Cargo.toml` anheben (und `Cargo.lock` aktualisieren). Der Tag muss exakt `v<Version>` lauten, sonst bricht der Workflow ab.
2. `scripts/package.ps1` liest die Version aus `apps/desktop/Cargo.toml` (`[package] version`, Helfer `scripts/common.ps1`) und erzeugt `dist/nexpanel-<Version>-windows-x64.zip` und `dist/nexpanel-<Version>-windows-x64-setup.exe`, jeweils plus `.sha256`, passend zur Prüfung im Workflow. Das Paket enthält `VERSION.txt` und `THIRD-PARTY-NOTICES.md` (erzeugt von `scripts/gen-third-party-notices.ps1` aus `cargo metadata`, inkl. Lizenztexten aus der lokalen Cargo-Registry; die Registry-Quellen müssen vorhanden sein, ggf. vorher `cargo fetch --locked`).
3. Statuszeilen in `README.md`, `docs/testing.md` und `docs/package-readme.md` aktualisieren.
4. Änderungen per PR nach `main` bringen, CI muss grün sein.
5. Tag setzen und pushen: `git tag vX.Y.Z` und `git push origin vX.Y.Z`. Alternativ: Actions → Release → „Run workflow“ mit Tag (und `draft`).
6. Tag-Push erzeugt immer einen Entwurf. Nur der manuelle Lauf mit `draft = false` veröffentlicht direkt. Versionen unter 1.0 werden als Pre-release markiert.
7. Entwurf unter GitHub → Releases prüfen: Notizen (automatisch aus den Commits seit dem letzten Tag, plus fester Hinweisblock), Anhänge (`-setup.exe`, `.zip` und je eine `.sha256`).
8. Setup und Zip herunterladen und lokal prüfen:
   ```powershell
   (Get-FileHash .\nexpanel-X.Y.Z-windows-x64-setup.exe -Algorithm SHA256).Hash.ToLower()
   Get-Content .\nexpanel-X.Y.Z-windows-x64-setup.exe.sha256
   (Get-FileHash .\nexpanel-X.Y.Z-windows-x64.zip -Algorithm SHA256).Hash.ToLower()
   Get-Content .\nexpanel-X.Y.Z-windows-x64.zip.sha256
   ```
   Je Datei müssen beide Werte übereinstimmen.
9. Entwurf veröffentlichen („Publish release“).

## Linux-Pakete

Derselbe Workflow hat einen zweiten Job `release-linux` (Ubuntu 22.04, glibc 2.35, Rust 1.96.1). Er läuft nach dem Windows-Job (`needs: release`), prüft ebenfalls, dass der Tag zur Version in `apps/desktop/Cargo.toml` passt, baut `nexpanel` im Release-Modus und hängt vier Dateien an das vom Windows-Job angelegte Release (Entwurf oder veröffentlicht): Er ändert keinen Windows-Anhang. Die Release-Notizen bekommen einen Abschnitt „Linux“ (Marker `<!-- linux-packages -->`, wird nur einmal angehängt).

| Anhang | Inhalt |
|---|---|
| `nexpanel-X.Y.Z-linux-x86_64.tar.gz` | Von `scripts/package-linux.sh`: ein Ordner `nexpanel-X.Y.Z-linux-x86_64/` mit `nexpanel`, `install.sh`, `uninstall.sh`, `share/` (Startmenü-Eintrag, Icons), `README.md`, `THIRD-PARTY-NOTICES.md`, `VERSION.txt` |
| `nexpanel-X.Y.Z-linux-x86_64.tar.gz.sha256` | `sha256sum`-Ausgabe (`<sha256-hex>  <Dateiname>`) |
| `nexpanel_X.Y.Z-1_amd64.deb` | Von `cargo deb` (Metadaten in `[package.metadata.deb]` in `apps/desktop/Cargo.toml`) |
| `nexpanel_X.Y.Z-1_amd64.deb.sha256` | `sha256sum`-Ausgabe |

Der Windows-Updater sucht nur `nexpanel-X.Y.Z-windows-x64-setup.exe` und `nexpanel-X.Y.Z-windows-x64-setup.exe.sha256` (`update/release.rs`); kein Linux-Name passt, ein Test (`linux_assets_never_match_the_windows_package`) hält das fest. Unter Linux gibt es in v1 keinen Updater (`platform::UI.updater` ist `false`: keine Einstellungskarte, kein Worker). Wer die Linux-Dateinamen ändert, prüft diesen Test und `scripts/package-linux.sh`.

Lokal (nur unter Linux x86_64; braucht GNU tar, `pwsh` für die Lizenzliste und die Build-Pakete aus `.github/workflows/ci.yml`):

```sh
./scripts/package-linux.sh              # baut mit cargo und packt dist/nexpanel-<Version>-linux-x86_64.tar.gz
./scripts/test-package-linux.sh         # installiert/deinstalliert in einem isolierten HOME
cargo install cargo-deb --locked --version '^3'
cargo deb -p nexpanel --no-build --output dist/    # nach package-linux.sh (liefert dist/linux/THIRD-PARTY-NOTICES.md)
```

Der CI-Job `package-linux` (`ci.yml`) macht dasselbe als Trockenlauf ohne Release-Build (eine Kopie von `/bin/true` ersetzt die Binärdatei) und fängt Fehler in den Skripten und in den `cargo-deb`-Metadaten vor dem Tag ab. Beim Hinzufügen einer Laufzeitbibliothek (z. B. `libpulse0` für Audio) die Liste `depends` in `apps/desktop/Cargo.toml` ergänzen und die Zeile in `packaging/linux/README.md` („Voraussetzungen“) anpassen. Icons: `python scripts/gen-linux-icons.py` erzeugt die PNGs aus der SVG-Quelle (`--tray` auch `assets/tray-48.png` und `tray-64.png`).

## Vor dem ersten öffentlichen Release

- [ ] Lizenz von NexPanel gewählt (`LICENSE`-Datei, siehe `docs/licensing.md`).
- [x] Drittlizenz-Datei im Paket (`THIRD-PARTY-NOTICES.md`, automatisch erzeugt).
- [ ] Lizenzen der Abhängigkeiten rechtlich geprüft (`docs/licensing.md`); Slint-Bedingungen und „Über NexPanel“ abgeglichen.
- [ ] Handtests aus `docs/testing.md` durchgeführt.
- [ ] Signierung entschieden: unsigniert (SmartScreen-Warnung) oder Zertifikat.
- [ ] Statusformulierung in `README.md` angepasst (kein „lokal, nicht gepusht“ mehr).

## Auto-Updater

NexPanel kann sich selbst aktualisieren (Einstellungen → Updates). Der Updater arbeitet nur mit dem hier beschriebenen Release-Format; ändern sich Name des Setups, Prüfsummenformat, `/NEXPANELUPDATE` oder der Mutex-Name in `scripts/installer.iss`, müssen `apps/desktop/src/update/` und das Inno-Skript gemeinsam angepasst werden.

### Was der Updater tut

- Prüft beim Start und danach höchstens einmal in 24 Stunden (Schalter „Automatisch prüfen (täglich)“, Standard an; Zeitstempel `last_update_check` in `settings.json`) sowie auf Klick bei „Jetzt prüfen“. Die Prüfung liest `https://api.github.com/repos/jona1502/nexpanel/releases` und nimmt die höchste Version, die neuer als die laufende ist. **Pre-Releases zählen mit** (alle Versionen unter 1.0 sind Pre-Releases). Entwürfe sind für den Updater unsichtbar.
- Lädt und installiert **nie von selbst**: Erst der Klick auf „Jetzt aktualisieren“ startet Download, Prüfung und das Setup, das installiert und NexPanel neu startet. Beim Neustart gehen laufende Timer verloren (der Timerzustand wird ohnehin nicht über App-Neustarts gespeichert).
- Aktualisiert nur Installationen aus dem Setup-Programm (Ordner mit passender `.nexpanel-install.json` und `unins000.exe`). Installationen per `install.ps1` aus dem Zip, Entwicklungs-Builds und kopierte Ordner können nur prüfen; bei einer neuen Version zeigt der Updates-Abschnitt den Hinweis, das Setup von GitHub herunterzuladen und auszuführen.

### Anforderungen an ein Release

Damit ein Release für den Updater sichtbar ist, müssen Setup und seine Prüfsumme exakt so heißen (Tag `vX.Y.Z[-pre]`, `X.Y.Z[-pre]` ist die Version). Releases bis 0.2.2 haben keine Setup-Prüfsumme und sind für den Updater unsichtbar.

| Anhang | Inhalt |
|---|---|
| `nexpanel-X.Y.Z-windows-x64-setup.exe` | Inno-Setup-Installer (`scripts/installer.iss`, gebaut von `package.ps1`, braucht Inno Setup 6; `-SkipInstaller` überspringt ihn). Der Updater lädt und startet ihn |
| `nexpanel-X.Y.Z-windows-x64-setup.exe.sha256` | Eine Zeile `<sha256-hex>  <Dateiname>` (Ausgabe von `package.ps1`) |
| `nexpanel-X.Y.Z-windows-x64.zip` | Von `scripts/package.ps1`: `nexpanel.exe`, `install.ps1`, `uninstall.ps1`, `README.md`, `THIRD-PARTY-NOTICES.md`, `VERSION.txt`, alles flach ohne Unterordner. Für manuelle Installation und für den In-Place-Updater von NexPanel 0.2.x (weiter mitliefern) |
| `nexpanel-X.Y.Z-windows-x64.zip.sha256` | Wie oben, für das Zip |

Der Updater lehnt ab: Version nicht neuer als die laufende (kein Downgrade), angekündigte oder tatsächliche Größe über 100 MiB, falsche Prüfsumme oder eine Prüfsummenzeile für einen anderen Dateinamen (anderes Release, Zip), Setup ohne `MZ`-Kopf. Die Version steckt im Dateinamen, den die Prüfsummenzeile nennt. Die Download-URLs werden aus dem Tag gebildet, nicht aus der API-Antwort übernommen.

### Netzwerk

Nur HTTPS, nur diese Hosts (exakt; Weiterleitungen werden einzeln geprüft, höchstens 5): `api.github.com` (Release-Liste), `github.com` (Download-URL), `objects.githubusercontent.com` und `release-assets.githubusercontent.com` (Ziel der GitHub-Weiterleitung für Release-Anhänge). Umsetzung mit WinHTTP (keine zusätzliche Abhängigkeit), alles im Hintergrund-Thread, Timeouts je Schritt, Gesamtfrist 30 s für die Liste und 10 min für das Setup. Übertragen werden die Anfrage-URL, die IP-Adresse und der Kopf `User-Agent: NexPanel-Updater/<Version>`; keine Kennung, keine Telemetrie. Wer keine Abfrage bei GitHub will, schaltet „Automatisch prüfen“ aus und klickt nie auf „Jetzt prüfen“.

### Sicherheitshinweis

- Die Releases sind **nicht signiert**. Die SHA256-Prüfsumme liegt im selben Release wie das Setup. Sie beweist deshalb nur, dass der Download vollständig und unverändert angekommen ist, **nicht**, dass das Release echt ist: Wer das Release (oder das GitHub-Konto) kontrolliert, kann Setup und Prüfsumme gemeinsam austauschen. Authentizität gäbe erst eine Signatur (Authenticode oder minisign) mit einem fest eingebauten öffentlichen Schlüssel; das ist eine offene Entscheidung (siehe „Signierung“ oben).
- Das vom Updater gespeicherte Setup trägt keine Mark-of-the-Web-Kennzeichnung; SmartScreen warnt beim Start daher nicht.
- Der Hinweistext im Updates-Abschnitt der Einstellungen sagt dasselbe über die Prüfsumme.

### Ablauf der Installation

NexPanel schreibt nichts in seinen Installationsordner und startet sich nicht selbst neu (das frühere Umbenennen der laufenden exe nach `.old` und der Neustart mit `--wait-pid` fielen bei Microsoft Defender als verdächtiges Verhalten auf):

1. Setup und Prüfsumme laden, prüfen (siehe oben).
2. Setup in einen neuen Ordner `%TEMP%\nexpanel-update-<zufällig>\` schreiben (Datei wird neu angelegt, nie überschrieben).
3. Setup starten mit `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /NEXPANELUPDATE /LOG="<Ordner>\setup.log"`, ohne darauf zu warten. Danach beendet sich NexPanel über denselben Weg wie „Beenden“ im Tray-Menü.
4. Das Setup wartet wegen `/NEXPANELUPDATE` bis zu 60 s, bis NexPanel den Single-Instance-Mutex `Local\NexPanel.Panel` freigegeben hat (statt `AppMutex`, das im stillen Modus sofort abbrechen würde). Läuft NexPanel danach noch, bricht es ohne Änderung ab.
5. Das Setup ersetzt die Dateien, schreibt `.nexpanel-install.json` neu und startet am Ende `nexpanel.exe --background`, also nur im Tray, auch nach einem Fehler oder Abbruch (dann die bisherige Version).
6. Beim nächsten Start entfernt NexPanel heruntergeladene Setups aus `%TEMP%\nexpanel-update-*`; die Ordner mit `setup.log` bleiben sieben Tage zur Fehlersuche. Reste (`*.old`, `*.new`) eines In-Place-Updates von 0.2.x im Installationsordner werden ebenfalls entfernt.

Kann das Setup nicht gespeichert oder gestartet werden, meldet der Updates-Abschnitt den Fehler, NexPanel läuft weiter und „Jetzt aktualisieren“ kann erneut versucht werden. `--wait-pid <PID>` versteht NexPanel weiterhin, weil der Updater von 0.2.x die neue Version so startet.
