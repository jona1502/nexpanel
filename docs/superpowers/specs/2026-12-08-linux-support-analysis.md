# Linux-Unterstützung: Analyse und Umsetzungsplan (Phase 0)

Stand: 2026-12-08, Branch `feat/linux-support` (von `main` @ `97b0cd0`, v0.2.2). Reine Analyse,
es wurde nichts portiert und nichts gebaut. Alle Pfade relativ zum Repo-Root; Zeilenangaben
beziehen sich auf diesen Stand. Aufwand: S = Stunden bis 1 Tag, M = 2 bis 4 Tage, L = 1 Woche
oder mehr. Aussagen mit "(ungeprüft)" stammen aus Kenntnis der Linux-Seite, nicht aus dem Repo.

## 0. Kurzfassung

1. **Eine Stub-Schicht für Nicht-Windows existiert bereits.** Alle `windows::`-/`winreg`-/`wmi`-Zugriffe
   liegen hinter `#[cfg(windows)]` (Grep über `apps/desktop/src`), die Windows-Crates sind
   `[target.'cfg(windows)'.dependencies]` (`apps/desktop/Cargo.toml:20-25`), und fast jedes Modul hat
   ein `#[cfg(not(windows))]`-Gegenstück (z. B. `tray.rs:781-810`, `hotkey.rs:425-441`,
   `services/audio.rs:1263-1288`). Das Crate kompiliert für Linux sehr wahrscheinlich schon
   oder nach kleinen Korrekturen. Das ist **auf diesem Rechner nicht prüfbar** (siehe 3.1).
2. **Wayland ist der Hauptblocker, nicht der Code.** Popup-Positionierung am Tray
   (`platform.rs:139-212`), Always-on-top (`ui/main.slint:74`) und globaler Hotkey
   (`hotkey.rs`) funktionieren unter Wayland nicht wie unter Windows. X11 (bzw. XWayland
   erzwingen) ist für v1 der realistische Weg.
3. **Drei große Brocken:** Tray (`tray.rs`, ca. 580 Zeilen Win32), Audio (`services/audio.rs:521-1262`,
   ca. 740 Zeilen Core Audio) und Display (`services/display.rs:287-917`, ca. 630 Zeilen dxva2/WMI).
   Die plattformneutrale Logik darum (Gruppierung, Debounce, Zustandsmaschinen) ist sauber getrennt
   und wiederverwendbar.
4. **Lücken, die kein Stub abdeckt:** Single-Instance (`platform::Instance` hat kein
   Nicht-Windows-Gegenstück, `main.rs:68-78` ist `cfg(windows)`), Suspend-feste Uhr
   (`clock.rs:23-28` nutzt `Instant`, zählt unter Linux die Standby-Zeit nicht), Pfade
   (`config.rs:233-238` nur `LOCALAPPDATA`), App-Suche (nur `.lnk`/AppsFolder).
5. **Updater, Installer, CI, Release sind komplett Windows-gebunden** (WinHTTP, `.zip` mit
   `MZ`-Prüfung, Inno Setup, PowerShell, `windows-latest`). Empfehlung: Updater unter Linux in v1
   aus, Auslieferung als `.tar.gz` + Installscript und/oder `.deb`.

## 1. Inventar

### 1.1 Build, Abhängigkeiten, Workspace

| Bereich | Stelle | Was | Linux | Aufwand | Risiko |
|---|---|---|---|---|---|
| Windows-Crates | `apps/desktop/Cargo.toml:20-25` | `wmi`, `winreg`, `windows`, `windows-core` nur unter `cfg(windows)` | bereits korrekt gegated | - | niedrig |
| Slint-Backend | `Cargo.toml:10` | `backend-winit` + `renderer-software` | `backend-winit` aktiviert X11 und Wayland (`i-slint-backend-selector` Features `backend-winit-x11`/`-wayland`); Software-Renderer läuft über softbuffer. Lockfile enthält `wayland-*`, `x11rb`, `zbus`, `arboard` schon | S | niedrig |
| `build.rs` | `apps/desktop/build.rs:5-9` | `embed_resource` (Manifest) nur bei `CARGO_CFG_TARGET_OS=windows` | schon korrekt; `embed-resource` steht als unbedingte Build-Dependency (`apps/desktop/Cargo.toml:27-29`), baut auf Linux als No-op, kann auf `cfg(windows)` verengt werden | S | niedrig |
| `windows_subsystem` | `main.rs:1` | `cfg_attr(not(debug_assertions), windows_subsystem = "windows")` | unter Linux wirkungslos | - | - |
| Workspace | `Cargo.toml:2` | Mitglied `spikes/ddc` hat nur `windows`-Dependency (`spikes/ddc/Cargo.toml:9`) | `cargo check --workspace` unter Linux ist riskant (ungeprüft). Linux-Jobs mit `-p nexpanel` fahren oder Spike per `exclude`/`default-members` ausnehmen | S | niedrig |
| Toolchain | `rust-toolchain.toml:4` | `targets = ["x86_64-pc-windows-msvc"]` | Linux-Target für Dev ergänzen (siehe 3.1); lokal installiert ist nur `x86_64-pc-windows-msvc` | S | niedrig |

### 1.2 Anwendungsmodule

| Bereich | Stelle | Was es tut, Windows-API | Linux-Gegenstück | Aufw. | Risiko |
|---|---|---|---|---|---|
| **Tray** | `tray.rs:197-780` (`mod win`), Stub `:781-810`; Genutzt `main.rs:666-735`, Events `tray.rs:9-26` | Eigener Win32-Host (ADR-001): `Shell_NotifyIconW` v4, GUID-Bindung, `TaskbarCreated`-Retry, Kontextmenü (`TrackPopupMenuEx`), Balloon-Notification, `WM_POWERBROADCAST` (Resume), `WM_DISPLAYCHANGE`/`WM_DEVICECHANGE` (Topologie), `Shell_NotifyIconGetRect` (Icon-Rechteck), `GetForegroundWindow`, `GetAsyncKeyState` (Klick-Race) | StatusNotifierItem per `ksni` (zbus, Menü per dbusmenu) oder eigenes zbus. Benachrichtigung: `org.freedesktop.Notifications`. Resume: logind-Signal `PrepareForSleep(false)`. Topologie: RandR (X11) oder Polling/udev-drm. Icon-Rechteck gibt SNI nicht her (`icon_rect() -> None` wie im Stub), `Activate(x,y)` liefert unter X11 Klick-Koordinaten. `TrayHost::new` nimmt `Box<dyn Fn(TrayEvent)>` ohne `Send` (`tray.rs:781-790`); ksni ruft aus eigenem Thread, also Event-Brücke per Channel + `slint::invoke_from_event_loop`. GNOME zeigt SNI nur mit AppIndicator-Extension | L | hoch |
| **Popup-Positionierung** | `platform.rs:139-210` (`position`), Rechenkern `:8-95` (pur, getestet) | `GetCursorPos`, `MonitorFromPoint`, `GetMonitorInfoW` (Arbeitsbereich), dann `winit::set_outer_position` | Rechenkern `popup_bounds_at`/`icon_popup_position` bleibt. Eingabe unter X11: Monitorliste aus winit (`available_monitors`), Arbeitsbereich per `_NET_WORKAREA` (x11rb), Cursor per `XQueryPointer`. **Wayland:** `set_outer_position` ist wirkungslos, Client darf nicht positionieren; Ausweich: XWayland erzwingen oder layer-shell (nicht GNOME) | M | hoch |
| **Alt-Tab/Taskbar** | `platform.rs:100-137`, `main.rs:486-495` (`with_skip_taskbar`), `search_controller.rs:213` | `WS_EX_TOOLWINDOW` setzen, `WS_EX_APPWINDOW` löschen | X11: Fenstertyp UTILITY/`_NET_WM_STATE_SKIP_TASKBAR` über winit-X11-Attribute (ungeprüft). Wayland: nichts nötig/möglich. Stub existiert (`platform.rs:136-137`) | S | niedrig |
| **Fokus-/Blur-Schließen** | `main.rs:555-570`, `:1213-1221`; `tray.rs` `is_foreground`/`tray_pressed`; `popup_state.rs` | Popup schließt bei Fokusverlust; Windows braucht Heuristik gegen Tray-Klick-Race | `WindowEvent::Focused(false)` kommt von winit auch unter Linux; `is_foreground`/`tray_pressed` bleiben Stubs (`true`/`false`). Mutter/KWin vergeben Fokus an neue Fenster nicht immer (Focus-Stealing-Prevention): im Test prüfen | M | mittel |
| **Globaler Hotkey** | `hotkey.rs:270-423` (`mod win`), Stub `:425-445`; Verdrahtung `main.rs:738-770`; Konfiguration `config.rs:90-100`, `ui/main.slint:120` | Verstecktes Message-Fenster, `RegisterHotKey` (`MOD_*`, `VK_*`), `WM_HOTKEY` über die Slint-Message-Pump. `Hotkey` selbst enthält Win32-Konstanten (`hotkey.rs:8-17`), Fehlercode 1409 als Konflikt (`:15-16`, `:67-78`) | X11: `XGrabKey` über `x11rb` (schon im Lockfile) mit NumLock-/CapsLock-Maskenvarianten. Wayland: Portal `org.freedesktop.portal.GlobalShortcuts` (`ashpd`/zbus, KDE ab 5.27, GNOME ab 48, ungeprüft); Nutzer bestätigt die Belegung, App kann nur `ALT+space` vorschlagen. XGrabKey sieht unter Wayland keine Tasten, wenn ein natives Wayland-Fenster Fokus hat. `Hotkey` muss vom Win32-Format entkoppelt werden (Modifier-Bitflags + abstrakte Taste). `Alt+Leertaste` belegen GNOME/KDE als Fenstermenü: Standardvorschlag ändern (z. B. `Strg+Leertaste` oder `Super+Leertaste`) | M (X11) + M (Portal) | hoch |
| **Audio** | `services/audio.rs:521-1262` (`mod native`), Stub `:1263-1288`; pur `:1-520`; Schnittstelle `spawn`/`Backend::{new,mark,refresh,peaks,write}` | Core Audio: `IMMDeviceEnumerator`, `IAudioEndpointVolume`, `IAudioSessionManager2`, `IAudioMeterInformation` (Pegel), Event-Callbacks `IMMNotificationClient`/`IAudioSessionNotification` (COM `#[implement]`), Prozesspfad per `QueryFullProcessImageNameW`, App-Icons per `SHGetFileInfoW`+`GetIconInfo` (`:674-687`) | PulseAudio-Protokoll (läuft auch auf PipeWire via `pipewire-pulse`): Master = Default-Sink, Apps = Sink-Inputs, Ereignisse = `pa_context_subscribe`, Pegel = Monitor-Stream mit `PEAK_DETECT`. Crate `libpulse-binding` (braucht System-Lib `libpulse`, in CI `libpulse-dev`) oder rein Rust `pulseaudio`-Crate (ungeprüft). Icons: `application.icon_name`/Binary → `.desktop`/Icon-Theme. Gruppierungs-/Debounce-Logik (`groups`, `Pending`, `Dirty`, `worker`) bleibt unverändert; Windows-spezifisch in der pur-Schicht sind nur `is_store_host` (`:40-45`) und die Backslash-Normalisierung (`:36-38`). `AudioChange`-Doc nennt Core Audio (`services/mod.rs`), nur Kommentar | L | hoch |
| **Display-Helligkeit** | `services/display.rs:287-917`, Stub `:918-939`; pur `:1-286` | `EnumDisplayMonitors`, `GetPhysicalMonitorsFromHMONITOR`, `Get/SetMonitorBrightness`, `Get/SetVCPFeature` (VCP 0x10), WMI `WmiMonitorBrightness(Methods)` für Laptop-Panels, `QueryDisplayConfig` für Zuordnung | Laptop: `/sys/class/backlight/*/brightness`; Schreiben ohne root über logind `org.freedesktop.login1.Session.SetBrightness` (zbus). Extern per DDC/CI: `/dev/i2c-*` (`ddc-hi`-Crate oder `ddcutil` als Subprozess); braucht Kernelmodul `i2c-dev` und Gruppenrechte (udev-Regel), ist am Desktop oft nicht eingerichtet. Wiederverwendbar: `native_value`, `percentage`, `queue`, `run`-Schleife, Retry/Probe-Logik | M (Backlight) + L (DDC) | mittel |
| **System-Monitor** | `services/system.rs:335-589`, Stub `:590-602`; `Sampler`-Trait `:51-56` | `GetSystemTimes` (CPU), `GlobalMemoryStatusEx` (RAM), DXGI-Adapter + PDH-Zähler `GPU Engine`/`Adapter Memory` (GPU, VRAM) | CPU `/proc/stat`, RAM `/proc/meminfo` (MemTotal-MemAvailable): je S. GPU: AMD `/sys/class/drm/card*/device/gpu_busy_percent`, `mem_info_vram_*`; NVIDIA über NVML (`nvml-wrapper`, dlopen); Intel schwer (ungeprüft). `cpu_percent`, `build_snapshot`, `view` bleiben. Hinweis: `CpuTimes.kernel` enthält unter Windows die Leerlaufzeit (`system.rs:116`), Mapping von `/proc/stat` entsprechend anpassen | S (CPU/RAM) + M-L (GPU) | niedrig |
| **Autostart** | `platform.rs:224-352` (Registry `Run` + `StartupApproved\Run`), Stubs `:345-352`, `:374-381`; Nutzung `settings_worker.rs:41`, `:83-97` (Rollback), `main.rs:457`; Text `ui/main.slint:304`, `nexsearch/commands.rs:46-54` | `winreg` HKCU, Befehl `"<exe>" --background` | `$XDG_CONFIG_HOME/autostart/nexpanel.desktop` (`Exec=<exe> --background`, `X-GNOME-Autostart-enabled`). Lesen = Datei existiert, Exec passt zur aktuellen Exe (analog `autostart_matches`, `platform.rs:19-21`). `AutostartValue` wird Dateiinhalt (`Option<String>`). Die Task-Manager-Logik (`startup_approved_*`) entfällt. Im Flatpak/Snap: Background-Portal | S | niedrig |
| **Single-Instance** | `platform.rs:408-462` (`Instance`), **ohne** Nicht-Windows-Variante; `main.rs:68-78`, `:1199-1202` | Named Mutex `Local\NexPanel.Panel` + Named Event `Local\NexPanel.Open` (2. Instanz weckt die erste) | `flock` auf `$XDG_RUNTIME_DIR/nexpanel.lock` + Unix-Socket (`.../nexpanel.sock`) für "Öffnen"-Signal, nur `std` + `libc`/`rustix`; Alternative D-Bus-Name per zbus. Ohne diese Stufe laufen unter Linux beliebig viele Instanzen (jede mit eigenem Tray) | S-M | mittel |
| **Warten auf Prozessende** | `platform.rs:383-406`, Stub gibt `true` | `OpenProcess`+`WaitForSingleObject` (Updater-Neustart, `--wait-pid`, `main.rs:60-70`, `:462-467`) | Nur nötig, wenn der Updater unter Linux läuft; sonst Stub lassen. Sonst `pidfd_open` oder `kill(pid,0)`-Polling | S | niedrig |
| **Alarm/Beep** | `platform.rs:213-222` | `MessageBeep(MB_ICONINFORMATION)` | Freedesktop-Sound-Theme per `canberra-gtk-play`/`paplay /usr/share/sounds/freedesktop/stereo/...` als Subprozess, sonst Notification-Sound | S | niedrig |
| **Fehlerdialog** | `platform.rs:354-373`, `main.rs:409-430` | `MessageBoxW` bei Start-/Shutdown-Fehlern | Stubs schreiben nach stderr. Besser: `zenity`/`kdialog` falls vorhanden, sonst Notification + stderr | S | niedrig |
| **Zeitquelle** | `clock.rs:17-28` | `QueryInterruptTime` (zählt Standby mit; Kommentar `:3-9` begründet das) | Fallback `Instant::now` ist nicht suspend-fest unter Linux (`CLOCK_MONOTONIC` pausiert). Ersatz: `clock_gettime(CLOCK_BOOTTIME)` per `libc`/`rustix`. Sonst laufen Countdown/Stoppuhr nach Standby nach | S | mittel |
| **Pfade Settings/Logs** | `config.rs:233-238`, `logging.rs:178-184` | `%LOCALAPPDATA%\NexPanel\settings.json`; Logs daneben (`\logs`) | Settings `$XDG_CONFIG_HOME/nexpanel/settings.json` (Fallback `~/.config`), Logs `$XDG_STATE_HOME/nexpanel/logs` (Fallback `~/.local/state`). `logging::log_dir` leitet aus dem Settings-Pfad ab und muss getrennt werden. Fehlertext "LOCALAPPDATA fehlt" anpassen. Crate `dirs` oder 15 Zeilen Eigenbau | S | niedrig |
| **App-Suche (NexSearch)** | `nexsearch/launcher.rs:44-131` (`StartMenuSource`, `.lnk`, `ProgramData`/`APPDATA`), `nexsearch/appsfolder.rs` (COM `IShellItem`, Stub `:38-43`), `launcher.rs:192-199` (`start_menu`) | Index aus Startmenü-`.lnk` und `shell:AppsFolder` (Store-Apps) | Neue Quelle `DesktopEntrySource`: `*.desktop` in `$XDG_DATA_DIRS/applications` und `~/.local/share/applications`, Felder `Name`/`Name[de]`, `Exec`, `Type=Application`, `NoDisplay`, `Hidden`, `OnlyShowIn`/`NotShowIn`. Trait `AppSource` ist bereits der Austauschpunkt (`launcher.rs:21-24`); Scoring/Index bleiben. `AppEntry.path` wird `.desktop`-Datei | M | niedrig |
| **Starten/Zwischenablage/Cursor-Monitor** | `search_window.rs:222-405` (`mod win`), Stubs `:407-416`; `ActionHost`-Trait `:196-203` | `ShellExecuteW` (auf Thread, COM), Win32-Zwischenablage (`CF_UNICODETEXT`), `GetCursorPos`+`GetDpiForMonitor` für Suchfenster-Platzierung | Starten: `Exec` selbst parsen (Feldcodes `%f %u ...` entfernen) und detached spawnen (`process_group(0)`) oder `gio launch`. Zwischenablage: `arboard` (steckt schon als Dep von i-slint-backend-winit im Baum), Wayland-Feature `wayland-data-control`; X11 braucht lebenden Besitzer-Prozess. Cursor-Monitor: X11 `XQueryPointer`; Wayland nicht erfragbar, Fallback Monitor des letzten Fokus/Primärmonitor. `window_bounds` (pur) bleibt | M | mittel |
| **Plattformneutral** | `accent.rs`, `nexsearch/{calc,commands,mod}.rs`, `popup_state.rs`, `ui_models.rs`, `meter.rs`, `time_input.rs`, `time_tools.rs`, `settings_worker.rs` (bis auf `platform::*`-Aufrufe), `search_controller.rs` (außer Fensteraufrufe), `HotkeyManager` | Reine Logik, Zustandsmaschinen, Rechner | unverändert | - | niedrig |
| **UI-Texte/Schrift** | `ui/main.slint:238,304,330`, `ui/dropdown.slint:40,161` (`font-family: "Segoe UI"`), `config.rs:98` (`WinAltSpace`), `ui/main.slint:120` (`Win+Alt+Leertaste`) | Windows-Begriffe, Segoe UI | Segoe UI fehlt auf Linux, Slint fällt auf Systemschrift zurück (Optik prüfen, ggf. Familie `""`/Liste). "Mit Windows starten", "Windows 11", "Win+..." per Rust-Property plattformabhängig setzen (Linux: "Mit Anmeldung starten", "Super"). Config-Enum `WinAltSpace` per Serde-Alias stabil halten | S | niedrig |

### 1.3 Updater

| Stelle | Was | Linux | Aufw. | Risiko |
|---|---|---|---|---|
| `update/winhttp.rs` (310 Z.), `update/mod.rs:12-13`, `:19-33` | WinHTTP-Transport hinter `engine::Transport` (`engine.rs:45-52`); Stub liefert Fehler "Updates benötigen Windows" | HTTP-Client (`ureq` + rustls) hinter demselben Trait; Host-Allowlist/Redirect-Policy in `update/net.rs` ist pur und bleibt | M | mittel (neue Dependency, TLS) |
| `update/release.rs:54-56` | Asset `nexpanel-<v>-windows-x64.zip` | Plattformabhängiger Name (`...-linux-x64.tar.gz`) | S | niedrig |
| `update/engine.rs:16`, `:164-170` | `nexpanel.exe`, `MZ`-Header-Prüfung | `nexpanel` + ELF-Magic `\x7fELF`; Paketformat (zip vs tar.gz: `update/zip.rs` kann nur zip) | S-M | mittel |
| `update/install.rs:1-12`, `:74-79`, `:308-314` | `.new`/`.old`-Rename-Tanz für laufende Exe, Marker `.nexpanel-install.json`, Pfadvergleich lowercase + Backslash, `--wait-pid` | Unter Linux darf die laufende Datei einfach per `rename` ersetzt werden; Pfadvergleich muss case-sensitiv und ohne Backslash-Normalisierung laufen | M | mittel |
| Empfehlung | | Updater unter Linux in v1 **deaktivieren** (Paketmanager/manuell); UI-Abschnitt "Updates" ausblenden (`main.rs:apply_update`, `update_managed`) | S | niedrig |

### 1.4 Installer, Packaging, CI

| Stelle | Was | Linux | Aufw. |
|---|---|---|---|
| `scripts/installer.iss` (97 Z.) | Inno-Setup, per-User, `AppMutex=Local\NexPanel.Panel` | entfällt; Ersatz je nach Entscheidung (tar.gz+`install.sh`, `.deb` via `cargo-deb`, AppImage) | M |
| `scripts/package.ps1`, `install.ps1`, `uninstall.ps1`, `test-package.ps1`, `common.ps1`, `gen-third-party-notices.ps1` | PowerShell-Paketierung, Marker-Datei, Startmenü-Verknüpfung | Linux-Pendant als `scripts/package-linux.sh` (Binary, `.desktop`, Icon, `THIRD-PARTY-NOTICES.md`, `VERSION.txt`, sha256) | M |
| `apps/desktop/nexpanel.manifest`, `nexpanel.rc` | DPI-Manifest, nur Windows | entfällt (gegated in `build.rs`) | - |
| `assets/tray-*.png` (16/20/24/32) | Tray-Icons, eingebettet in `tray.rs:250-255` | SNI braucht Icon-Pixmap (ARGB) oder Theme-Icon-Name; 32/48/64 px ergänzen; `.desktop`-Icon (Hicolor-Theme, SVG/PNG) | S |
| `.github/workflows/ci.yml:11-33` | Nur Job `desktop` auf `windows-latest` (fmt, check, clippy, test, release, Paket) | Zusätzlicher Job `desktop-linux` auf `ubuntu-latest` (siehe Phase 1) | S |
| `.github/workflows/release.yml:25-` | Nur Windows-Release (zip + setup.exe), Tag-Prüfung gegen `Cargo.toml` | Zweiter Job oder Matrix; gemeinsames `gh release create` | M |

## 2. Architekturvorschlag

### 2.1 Ist-Zustand

Das Projekt trennt Plattform schon konsequent, aber **pro Datei**: `#[cfg(windows)] mod win/native`
plus `#[cfg(not(windows))]`-Stub. Gute vorhandene Nahtstellen (Traits):

- `hotkey::HotkeyBackend` (`hotkey.rs:86-89`) mit `HotkeyManager<B>` und Mock in den Tests
- `services::system::Sampler` (`system.rs:51-56`)
- `nexsearch::launcher::AppSource` (`launcher.rs:21-24`)
- `search_window::ActionHost` (`search_window.rs:197-204`)
- `update::engine::Transport` (`engine.rs:45-52`)
- Services-Worker mit `native::Backend` (Audio/Display) und reinen Snapshot-Typen (`services/mod.rs`)

Nicht abstrahiert, sondern konkrete Windows-Typen: `TrayHost`, `Instance`, `position`,
`hide_from_alt_tab`, Autostart-Funktionen (`AutostartValue = Option<RegValue>`), Clipboard/Launch
(freie Funktionen), `Hotkey` (Win32-Konstanten).

### 2.2 Zielstruktur

Beibehalten wird das Muster "pure Logik + dünne Backends", aber die Backends wandern in
ein einheitliches Modul, damit ein dritter Zweig nicht in 15 Dateien verstreut `cfg` braucht:

```
apps/desktop/src/
  platform/
    mod.rs        // pur: Area, Anchor, popup_bounds*, TRAY_ICON_SIZES, autostart_command, ...
                  // cfg-Auswahl: #[cfg(windows)] mod windows; #[cfg(target_os="linux")] mod linux;
                  //              #[cfg(not(any(windows, target_os="linux")))] mod stub;
                  // pub use <aktiv>::*;
    windows.rs    // Registry-Autostart, Instance (Mutex), alarm, MessageBox, position, hide_from_alt_tab
    linux.rs      // XDG-Autostart, Instance (flock+socket), alarm, position (X11), ...
    stub.rs       // heutige cfg(not(windows))-Stubs
  tray/{mod.rs (TrayEvent, pure Decoder/Filter), windows.rs, linux.rs}
  hotkey/{mod.rs (Hotkey, HotkeyManager, HotkeyBackend), windows.rs, x11.rs, portal.rs}
  services/{audio,display,system}/{mod.rs (pur), windows.rs, linux.rs}
  nexsearch/sources/{start_menu.rs, appsfolder.rs, desktop_entry.rs}
  update/transport/{winhttp.rs, ureq.rs}   // nur falls Updater unter Linux läuft
```

Regeln:

1. `#[cfg(target_os = "linux")]` statt `cfg(unix)`: kein Versprechen für macOS/BSD. Der Zweig
   `not(any(windows, linux))` behält die heutigen Stubs, damit `cargo check` überall läuft.
2. **Statische Dispatch** per Re-Export (`pub use imp::TrayHost`), keine `dyn`-Plattformobjekte.
   Traits nur dort, wo sie Tests/Mocks oder Laufzeitwahl brauchen: `HotkeyBackend`
   (X11 vs Portal wird zur Laufzeit gewählt), `AppSource`, `Sampler`, `Transport`, `ActionHost`.
3. Neue Traits für die heute konkreten Typen: `Autostart` (mit assoziiertem `Saved`-Typ statt
   `AutostartValue`), `SingleInstance`, `Notifier`. `TrayHost` bekommt einen
   plattformneutralen Event-Kanal (`TrayEvent` ist schon neutral, `tray.rs:9-26`).
4. `Hotkey` wird abstrakt: Modifier-Bitflags + `Key`-Enum; die Win32-Konstanten (`MOD_*`, `VK_*`)
   wandern nach `hotkey/windows.rs`, X11-Keysyms/Portal-String nach den Linux-Backends.
   `HotkeyError::Conflict` bleibt die gemeinsame Sprache.
5. Tests der puren Teile laufen auf beiden Plattformen in CI; Windows-spezifische Tests behalten
   `cfg(windows)` (`platform.rs:646`, `system.rs:857`).
6. Plattform-Texte (Autostart-Beschriftung, Hotkey-Namen, "Windows 11") kommen aus Rust in die
   Slint-Properties, nicht fest aus `.slint`.

Plattformunabhängig und unverändert nutzbar: Konfig-Modell und Serde, Popup-Zustandsmaschine,
Rechner/Befehle/Launcher-Scoring, Audio-Gruppierung/Debounce, Display-Worker-Schleife, System-Snapshot-
Aufbereitung, Release-JSON/Version/SHA-256/Zip-Parser, URL-Policy.

## 3. Phasenplan

Jeder Schritt ist ein eigener Commit (Conventional Commits) und lässt Windows grün
(`cargo fmt`, `clippy -D warnings`, `cargo test` im Windows-Job).

### 3.1 Phase 1: Crate kompiliert für Linux (Stubs)

**Prüfbarkeit auf diesem Rechner: nein, ohne Zusatzschritt.** `rustup target list --installed`
zeigt nur `x86_64-pc-windows-msvc`, es gibt also keine `rust-std` für
`x86_64-unknown-linux-gnu`. `cargo check --target x86_64-unknown-linux-gnu` bräuchte
`rustup target add` (hier bewusst nicht ausgeführt). Check braucht keinen Linux-Linker, aber ob
Build-Skripte der Abhängigkeiten System-Header verlangen, zeigt nur ein echter Lauf (ungeprüft;
Slint lädt X11/Wayland/xkbcommon per dlopen).

Optionen, nach Empfehlung geordnet:

1. **CI-Job `ubuntu-latest`** (verbindlich, auch später für Tests). `on: push` ist schon aktiv
   (`ci.yml:3-5`), jeder Push des Branches prüft es.
2. **WSL**: Distribution `Ubuntu` ist installiert (aktuell gestoppt). Dort `rustup` +
   `cargo check -p nexpanel -j 2` und später `cargo test`, schnelle Rückkopplung ohne Push.
3. `rustup target add x86_64-unknown-linux-gnu` lokal (nur mit Zustimmung); nur für `check`,
   nicht für `build`/`test`.

Schritte:

| # | Commit | Inhalt |
|---|---|---|
| 1.1 | `ci: add linux check job` | `ci.yml`: Job `desktop-linux` (ubuntu-latest, Rust 1.96.1), `cargo check -p nexpanel --locked`; bei Link-Fehlern `apt-get install` der benötigten `-dev`-Pakete |
| 1.2 | `fix: compile on linux` | Kompilierfehler beheben, die der erste Lauf zeigt (erwartet: wenige bis keine) |
| 1.3 | `ci: linux clippy and tests` | `cargo clippy -p nexpanel --all-targets -- -D warnings`, `cargo test -p nexpanel`; Tests mit Windows-Annahmen (Pfade `C:\...`, `ping`) prüfen |
| 1.4 | `build: scope windows-only parts` | `embed-resource` als `[target.'cfg(windows)'.build-dependencies]`; `spikes/ddc` aus Linux-Pfad nehmen; Linux-Target in `rust-toolchain.toml` |
| 1.5 | `feat(linux): paths follow XDG` | `config::default_path` + `logging::log_dir` (siehe 1.2); Einheitentests mit gesetztem/leerem `XDG_*` |

Ergebnis Phase 1: App startet unter Linux (X11) mit leerem Tray, ohne Audio/Display/Hotkey, mit
sinnvollen Fehlertexten. Start der App wird nicht in dieser Phase verlangt.

#### Ergebnis Phase 1 (2026-12-08)

- `x86_64-unknown-linux-gnu` ist lokal installiert (nur `rust-std`, kein Linker). `cargo check` und
  `cargo clippy --all-targets -- -D warnings` für `-p nexpanel` laufen sauber; Linken und Testlauf
  für Linux sind lokal nicht möglich und stehen dem CI-Job `desktop-linux` zu.
- Die Annahme "Crate kompiliert schon" stimmte: keine Kompilierfehler. Nötig waren nur
  `#[cfg_attr(not(windows), allow(dead_code))]` auf `platform`, `tray`, `services::audio`,
  `services::display` (pure Logik, deren Aufrufer nur die Windows-Backends sind; in Phase 2 wieder
  entfernen) und zwei Clippy-Ausnahmen auf den Stubs (`drop(tray)`, `Sampler::default()`).
- **Lokaler Check unter Windows-Host scheitert an `yeslogic-fontconfig-sys` (Slint/fontique):** das
  Build-Skript ruft `pkg-config` und bricht mit "pkg-config has not been configured to support
  cross-compilation" ab. `RUST_FONTCONFIG_DLOPEN=1` hilft nicht (`fontique` erwartet die gelinkten
  Symbole). Workaround ohne Installation: `PKG_CONFIG_ALLOW_CROSS=1` und `PKG_CONFIG` auf ein
  Stub-Skript, das nur `-lfontconfig` ausgibt (reicht für `check`/`clippy`, nicht für Linken). In CI
  entfällt das, dort liefert `libfontconfig1-dev` die echte Konfiguration.
- `embed-resource` ist jetzt eine Build-Dependency nur auf Windows-Hosts (`cfg(windows)` in
  `build.rs` meint den Host). Folge: ein Windows-Target von einem Linux-Host aus bekäme kein
  eingebettetes Manifest. Release-Builds laufen weiter auf Windows.
- `spikes/ddc` bleibt Workspace-Mitglied; der Linux-Job nutzt `-p nexpanel`, daher kein Ausschluss
  nötig. `rust-toolchain.toml` führt jetzt auch das Linux-Target (der Windows-Job lädt dadurch
  zusätzlich `rust-std` für Linux).
- Pfade: `config::default_path` und `config::default_log_dir` (neu, von `logging::log_dir` genutzt)
  folgen unter Nicht-Windows XDG (`XDG_CONFIG_HOME`/`XDG_STATE_HOME`, Fallback `HOME`; leere oder
  relative Werte werden ignoriert). Die reinen Auflösungsfunktionen sind mit Tests auch auf Windows
  abgedeckt. Die Wahl `cfg(not(windows))` (statt `target_os = "linux"`) vermeidet einen dritten Zweig.
- Ungeprüft bis zum ersten CI-Lauf: die apt-Paketliste des Linux-Jobs und `cargo test` unter Linux.

### 3.2 Phase 2: Plattformschicht herausziehen (rein mechanisch)

| # | Commit | Inhalt |
|---|---|---|
| 2.1 | `refactor: platform module dir` | `platform.rs` zu `platform/{mod,windows,stub}.rs`; pur bleibt in `mod.rs`; Verhalten gleich |
| 2.2 | `refactor: Autostart/SingleInstance/Notifier traits` | Typen statt `AutostartValue`/`Instance` unter `cfg`; `settings_worker.rs` nutzt Trait |
| 2.3 | `refactor: abstract Hotkey` | Win32-Konstanten nach `hotkey/windows.rs`, `Hotkey` mit Modifier-Flags/`Key`; Mapping-Tests |
| 2.4 | `refactor: split services native modules` | `services/{audio,display,system}/{mod,windows}.rs`; Tests bleiben im neutralen Teil |
| 2.5 | `refactor: tray module split` | `tray/{mod,windows}.rs`; Event-Kanal neutral |

Prüfbar: komplett auf Windows (Regressionen sichtbar im bestehenden Windows-Job und in den 336 `#[test]`-Funktionen).

#### Ergebnis Phase 2 (2026-12-08)

- Umgesetzt wie geplant, je Schritt ein Commit: `platform/{mod,windows,stub}.rs`, Traits
  `Autostart` (mit `type Saved`), `SingleInstance`, `Notifier` (Typen `SystemAutostart`, `Instance`,
  `SystemNotifier`), abstrakter `Hotkey`, `hotkey/{mod,windows,stub}.rs`,
  `services/{audio,display,system}/{mod,windows,stub}.rs`, `tray/{mod,windows,stub}.rs`. Windows-Verhalten
  unverändert; `cargo fmt --check`, `clippy --all-targets -D warnings` und `cargo test -p nexpanel`
  (343 + 15 Tests, vorher 339 + 15) grün, Linux-`check` und `clippy` (Cross-Check mit pkg-config-Stub)
  sauber. Der Linux-CI-Job war schon nach Phase 1 grün (apt-Paketliste und `cargo test` stimmten).
- Es gibt noch keinen `linux`-Zweig: die `cfg(not(windows))`-Stubs bleiben der zweite Zweig. Er wird
  erst mit den Linux-Backends zu `cfg(target_os = "linux")` plus `stub` für den Rest (Abschnitt 2.2).
- Die `windows`-Module heißen wirklich `windows`. Wer darin `use super::*;` nutzt, holt das Modul
  `windows` in den Namensraum und `use windows::...` (die Crate) wird mehrdeutig (E0659). Deshalb
  importieren `platform`, `hotkey` und `tray` explizit. Die Services behalten den Modulnamen `native`
  und laden die Datei per `#[cfg(windows)] #[path = "windows.rs"] mod native;`, damit ihre vielen
  `super::*`-Zugriffe und alle `native::`-Aufrufe unverändert bleiben. Ein Linux-Backend nutzt dasselbe
  Muster (`#[path = "linux.rs"] mod native;`).
- `allow(dead_code)`: entfernt auf `platform` und `tray` (Windows-spezifische reine Funktionen wie
  `tool_window_style`, `autostart_command`/`autostart_matches`, `startup_approved_enabled`, die
  Win32-Nachrichtendekodierung, `ActivationFilter` und `Retry` wanderten samt Tests in die
  `windows.rs`; `pub`-Elemente eines `pub mod` warnen ohnehin nicht). Auf `tray` bleiben drei
  Hilfsfunktionen (`guarded`, `panic_message`, `contains`) mit je einem Einzel-Allow, weil das Linux-Tray
  sie nutzen soll. **Bleibt** auf `services::audio` und `services::display`: ihre reine Logik (Gruppen,
  Dirty-Flags, Probe/Retry, `native_value` usw., 19 Warnungen ohne Allow) hat auf Linux erst mit den
  Backends aus Phase 6/7 einen Aufrufer; die Aufteilung ändert daran nichts. In `audio` stehen
  zusätzlich die drei alten Einzel-Allows.
- Abweichungen: (1) `Hotkey` besteht aus `Modifiers` (Bitflags) und `Key::{Space, Char, Function}`;
  der Label-Fall "unbekannter Code" (`Win+0x70`) entfällt, F-Tasten heißen jetzt `F1`.. (nicht
  erreichbar, die Konfiguration kennt nur drei Leertasten-Kombinationen). (2) `HotkeyError::from_code`
  und der Fehlercode 1409 liegen jetzt in `hotkey/windows.rs` (inherent impl dort). (3) Die Stub-
  `Instance` erwirbt immer; `main.rs` braucht dadurch kein `cfg(windows)` mehr um die Instanz. (4)
  `Notifier` ist bewusst nur ein dünner Trait um `tray::notify`; Linux-Benachrichtigungen (5.2)
  hängen nicht am Tray. (5) Der "neutrale Event-Kanal" des Trays ist nur `TrayEvent`;
  `TrayHost::new` nimmt weiter `Box<dyn Fn(TrayEvent)>` ohne `Send`.
- Offen für Phase 3: `autostart_command`/`autostart_matches` sind Windows-Format (Anführungszeichen,
  case-insensitiv) und stehen daher in `platform/windows.rs`; ein XDG-Pendant braucht eigene
  Funktionen. `platform::SystemAutostart::Saved` ist auf Linux `()` und wird zu `Option<String>`
  (Dateiinhalt). `Instance` im Stub ist eine Attrappe bis 3.2. `Modifiers::SUPER` heißt im Label
  weiter "Win" (3.6). `pick_icon_size` hat nur noch Testaufrufer; `pick_icon_px`/`TRAY_ICON_SIZES`
  liegen in `platform/mod.rs` für den Linux-Tray (48/64 px ergänzen).

### 3.3 Phase 3: Grundlagen Linux

| # | Commit | Inhalt | Aufw. |
|---|---|---|---|
| 3.1 | `feat(linux): XDG autostart` | `.desktop` schreiben/lesen/Rollback, Tests im Temp-Verzeichnis | S |
| 3.2 | `feat(linux): single instance` | `flock` + Unix-Socket, Test mit zwei Prozessen | S-M |
| 3.3 | `fix(linux): suspend-safe clock` | `CLOCK_BOOTTIME` | S |
| 3.4 | `feat(linux): CPU/RAM sampler` | `/proc/stat`, `/proc/meminfo`; GPU zeigt "nicht verfügbar" | S |
| 3.5 | `feat(linux): alarm, error dialogs` | Sound/Notification-Fallbacks | S |
| 3.6 | `feat: platform specific UI strings and font` | Autostart-/Hotkey-/Versionstexte, Font-Fallback | S |

#### Ergebnis Phase 3 (2026-12-08)

- Je Schritt ein Commit (3.1 `feat(linux): XDG autostart`, 3.2 `feat(linux): single instance`,
  3.3 `fix(linux): suspend-safe clock`, 3.4 `feat(linux): CPU/RAM sampler`, 3.5 `feat(linux): alarm,
  error dialogs`, 3.6 `feat: platform specific UI strings and font`). Windows: `cargo fmt --check`,
  `clippy --all-targets -D warnings`, `cargo test -p nexpanel` grün (370 + 15 Tests, vorher 343 + 15);
  Linux-Cross-`check` und `clippy --all-targets -D warnings` (mit pkg-config-Stub) sauber. Die
  Linux-Tests laufen nur im CI-Job `desktop-linux` und sind lokal nicht ausgeführt. Der CI-Lauf des
  Phase-2-Pushs (`docs: record phase 2 results`) war vollständig grün (Windows und Linux).
- Zweig `cfg(target_os = "linux")` ist da, `stub` ist jetzt `cfg(not(any(windows, target_os =
  "linux")))`, aber nur für `platform`, `services/system` und `clock`. `hotkey`, `tray`,
  `services/{audio,display}` behalten `cfg(not(windows))` (Linux-Backends erst Phase 4 bis 7).
- Pure Teile liegen in eigenen Dateien mit `cfg(any(target_os = "linux", test))` und laufen daher
  auch unter Windows: `platform/xdg_autostart.rs` (Dateiinhalt erzeugen/erkennen, Lesen/Schreiben/
  Rollback mit übergebenem Pfad), `platform/desktop_tools.rs` (Kommandozeilen für Alarm/Dialog),
  `services/system/procfs.rs` (`/proc/stat`, `/proc/meminfo`), `clock::timespec_ms`.
- **3.1 Autostart:** `$XDG_CONFIG_HOME/autostart/nexpanel.desktop` (Fallback `~/.config`), geschrieben
  nur bei `write`/`restore` (also auf Nutzerbefehl, wie unter Windows). `Exec=` ist der Pfad in
  Anführungszeichen plus `--background`, gequotet nach Desktop-Entry-Spec auf beiden Ebenen (`"`,
  `` ` ``, `$`, `\` mit Backslash, Backslash im Dateiwert verdoppelt, `%` zu `%%`). Aktiv = `Exec` genau
  gleich (groß/klein zählt), `Hidden=true` und `X-GNOME-Autostart-enabled=false` schalten ab (Windows
  `StartupApproved`-Pendant). Schreiben über Temp-Datei + `rename`. `Saved = Option<String>` (Dateiinhalt),
  Rollback stellt auch eine vom Nutzer bearbeitete Datei bytegleich her. Pfad ohne gültiges UTF-8 oder mit
  Zeilenumbruch ist ein Fehler. Tests nutzen `tempfile`, nie `~/.config`.
- **3.2 Single Instance:** exklusiver `flock` auf `nexpanel.lock` per `std::fs::File::try_lock`
  (stabil seit Rust 1.89, kein `libc` dafür nötig) plus Unix-Socket `nexpanel.sock` für "Öffnen".
  Beides in `$XDG_RUNTIME_DIR`; ohne diese Variable ein privates `0700`-Verzeichnis
  `<tmp>/nexpanel-<uid>` (Besitzer, Modus und "kein Symlink" werden geprüft, sonst Fehler). Die zweite
  Instanz verbindet sich (bis 20 Versuche à 50 ms, falls die erste noch bindet) und beendet sich;
  ohne `signal_open` (autostart `--background`) bleibt sie still. Ein Socket nach Absturz wird ersetzt,
  der Lock verfällt mit dem Prozess. Tests: Ablauf im Prozess, Stale-Socket, `private_dir`, und ein
  Test mit zwei Prozessen (der Test startet sich selbst als Halter über `current_exe`).
- **3.3 Uhr:** `clock_gettime(CLOCK_BOOTTIME)`, Fallback `Instant` nur bei Fehlschlag des Syscalls.
- **3.4 CPU/RAM:** `/proc/stat` wird in das `GetSystemTimes`-Layout abgebildet (`idle` = idle + iowait,
  `user` = user + nice, `kernel` = system + irq + softirq + steal + idle), damit `cpu_percent` unverändert
  bleibt. RAM aus `MemTotal`/`MemAvailable` (Fallback free + buffers + cached). GPU/VRAM sind `None`, die
  UI zeigt "nicht verfügbar" (Entscheidung 4).
- **3.5 Alarm/Dialoge:** Alarm startet `canberra-gtk-play -i bell`, sonst `paplay`/`pw-play` mit
  `bell.oga` (erstes vorhandenes, ohne zu warten, Kindprozess wird in einem Thread eingesammelt), sonst
  Terminal-BEL. Start- und Shutdown-Fehler: `zenity`, sonst `kdialog`, sonst `notify-send`, nur mit
  `DISPLAY`/`WAYLAND_DISPLAY`, immer zusätzlich stderr. Argumente sind einzelne Werte (keine Shell),
  `zenity --no-markup`. Ein `main.rs`-Zweig `report_startup_error` ruft unter Linux das Plattform-Pendant.
  Bewusst nicht gebaut: Notification als Alarm-Ersatz (Phase 5.2 liefert `org.freedesktop.Notifications`).
- **3.6 UI-Texte/Schrift:** neue `ui/platform.slint` mit `global Platform` (Schrift, Autostart-Label,
  OS-Name, Helligkeitshinweis), Defaults = unveränderte Windows-Texte (Test prüft sie gegen
  `UiStrings::WINDOWS`). Jedes Fenster hat eine eigene Global-Instanz; `apply_platform_strings` setzt sie in
  Panel und Suchfenster. Linux: "Bei der Anmeldung starten (im Tray)", "NexPanel x · Linux", Systemschrift
  (`font-family` leer statt "Segoe UI"). `Hotkey::label()` nennt die Super-Taste "Super" außerhalb von
  Windows (`label_with` für feste Namen), die Hotkey-Namen im Dropdown kommen jetzt aus Rust
  (`SearchHotkey::ALL`), der Slint-Default bleibt als Windows-Wert.
- **Neue Abhängigkeit:** `libc = "0.2"` unter `[target.'cfg(target_os = "linux")'.dependencies]`; sie
  steckt schon im Lockfile (Slint/winit), nur der Eintrag von `nexpanel` kam dazu. Gebraucht für
  `clock_gettime(CLOCK_BOOTTIME)` und `getuid` (privates Fallback-Verzeichnis); `std` bietet beides nicht.
- Abweichungen vom Plan: Single-Instance ohne `libc::flock` (std genügt); `config::xdg_config_home` und
  `config::xdg_runtime_dir` als öffentliche Helfer ergänzt; das Fenster-Label "Win" ist nicht mehr
  fest im Slint-Text.
- Offen für Phase 4 und später: (1) Standard-Hotkey unter Linux (Entscheidung 7) und
  `SearchHotkey`-Varianten (`Super+Leertaste`/`Strg+Leertaste`) fehlen noch; `Alt+Leertaste` bleibt
  vorerst Default. (2) Windows-Wortlaut in NexSearch-Befehlen (`nexsearch/commands.rs`: Untertitel
  "Toggle start with Windows", Alias "start with windows") und im Tray-Menü ("Mit Windows starten",
  `tray/windows.rs`) ist noch fest; das Tray-Menü gehört zu 5.1. (3) Ein Autostart-`Exec` für
  Wayland-Sitzungen müsste `WINIT_UNIX_BACKEND=x11` setzen (Entscheidung 1); bisher steht nur
  `"<exe>" --background` drin. (4) Das `.desktop` hat kein `Icon=` (Phase 9.3). (5) `wait_for_process_exit`
  und `SystemNotifier` sind unter Linux weiter Attrappen. (6) Update-Pfad, `main.rs` `--wait-pid` unter
  Linux nicht geprüft (Updater bleibt aus).
- Handtests unter Linux (**nicht ausgeführt**, nur Windows-Host verfügbar):
  1. Einstellungen > "Bei der Anmeldung starten" einschalten: `~/.config/autostart/nexpanel.desktop` entsteht,
     `Exec=` zeigt auf die laufende Binärdatei; ausschalten: Datei weg. Im GNOME-Tweaks/KDE-Systemeinstellungen
     abschalten (`Hidden`/`X-GNOME-Autostart-enabled=false`): die App zeigt den Schalter als aus.
  2. Pfad mit Leerzeichen und Anführungszeichen (`/tmp/a b/"x"/nexpanel`): Autostart anlegen, ab- und
     anmelden, App startet mit `--background`.
  3. `nexpanel` zweimal starten: zweite Instanz beendet sich, das Panel der ersten öffnet sich; mit
     `nexpanel --background` als zweiter bleibt alles still. Ohne `XDG_RUNTIME_DIR` (`env -u
     XDG_RUNTIME_DIR nexpanel`) legt sie `/tmp/nexpanel-<uid>` mit Modus 700 an. Erste Instanz mit
     `kill -9` beenden: Neustart funktioniert (Lock frei, altes Socket ersetzt).
  4. Countdown 2 min starten, Rechner suspendieren (`systemctl suspend`) 1 min, aufwecken: der Countdown
     hat die Standby-Zeit verbraucht.
  5. System-Tab: CPU-Balken reagiert unter Last (`stress-ng` oder `yes > /dev/null`), RAM
     stimmt mit `free -m` ("available") überein, GPU zeigt "nicht verfügbar".
  6. Timer ablaufen lassen: Klang kommt (mit und ohne installiertes `canberra-gtk-play`); ein
     Start-/Shutdown-Fehler (z. B. Config-Ordner schreibgeschützt) zeigt einen zenity/kdialog-Dialog.
  7. Texte: Einstellungen zeigen "Bei der Anmeldung starten (im Tray)", Versionszeile "· Linux",
     Hotkey-Dropdown "Super+Alt+Leertaste", keine Segoe-Ersatzoptik (Systemschrift, Dropdown, Tooltips und
     Suchfenster prüfen). Ungeklärt bis dahin: ob ein leerer `font-family` in Slint wirklich die
     Standardschrift wählt (so dokumentiert, nicht gesehen).

### 3.4 Phase 4: NexSearch

| # | Commit | Inhalt | Aufw. |
|---|---|---|---|
| 4.1 | `feat(linux): .desktop app source` | Parser (`Name`, `Exec`, Filter), Tests mit Fixture-Dateien | M |
| 4.2 | `feat(linux): launch and clipboard` | Exec-Feldcodes, `arboard` | S-M |
| 4.3 | `feat(linux): x11 global hotkey` | `x11rb`, `XGrabKey`, Lock-Masken, Konflikt = `BadAccess` | M |
| 4.4 | `feat(linux): search window placement` | Cursor-Monitor, Arbeitsbereich unter X11, Fallback ohne Cursor | S-M |

#### Ergebnis Phase 4 (2026-12-09)

- Je Schritt ein Commit: 4.1 `feat(linux): .desktop app source`, 4.2 `feat(linux): launch apps and copy to
  the clipboard`, 4.3 `feat(linux): x11 global hotkey`, 4.4 `feat(linux): search window placement`; davor
  die Phase-3-Reste `feat(linux): default search hotkey Super+Space` und `feat(linux): platform specific
  command and hotkey wording`, danach `test(linux): hotkey switch with an unavailable X11 backend`.
  Windows: `cargo fmt --check`, `clippy --all-targets -D warnings`, `cargo test -p nexpanel` grün (428 + 15
  Tests, vorher 370 + 15). Linux-Cross-`check` und `clippy --all-targets -D warnings` (pkg-config-Stub) sauber.
  Die Linux-Tests laufen nur im CI-Job `desktop-linux` und sind lokal nicht ausgeführt. Der CI-Lauf zu
  `docs: record phase 3 results` (b72e6fb) war vollständig grün.
- **Linux-Dateien:** `nexsearch/desktop_entry.rs` (Parser, Locale, Exec-Zerlegung, Platzhalter; rein, `std`
  only) und `nexsearch/desktop_source.rs` (`DesktopEntrySource`, `plan_from_file`, `command`), `hotkey/linux.rs`
  (X11) mit dem reinen `hotkey/linux_keys.rs`, `search_window/linux.rs` (Starten, Zwischenablage, Platzierung)
  mit dem reinen `search_window/placement.rs`. Die reinen Dateien sind `cfg(any(target_os = "linux", test))`
  und laufen daher mit allen Tests auch unter Windows (Fixtures und `tempfile`, nie echte Nutzerdateien,
  keine Prozesse, kein X-Server).
- **4.1 `.desktop`-Index:** Ordner `$XDG_DATA_HOME/applications` (Fallback `~/.local/share`), dann
  `$XDG_DATA_DIRS` (Fallback `/usr/local/share:/usr/share`; relative Einträge ignoriert), neue Helfer
  `config::xdg_data_home`/`xdg_data_dirs`. Dateien-ID wie in der Spec (`kde/a.desktop` = `kde-a.desktop`): ein
  früherer Ordner verdeckt denselben Namen in einem späteren, auch wenn der frühere `Hidden`/`NoDisplay` ist.
  Gelesen werden `Type=Application`, `Name`, `Name[xx]` (Reihenfolge `de_DE@mod`, `de_DE`, `de@mod`, `de`;
  `LANGUAGE`, dann `LC_ALL`/`LC_MESSAGES`/`LANG`), `Exec`, `TryExec` (Pfad oder `PATH`), `Icon`, `Path`,
  `Terminal`, `NoDisplay`, `Hidden`, `OnlyShowIn`/`NotShowIn` (gegen `XDG_CURRENT_DESKTOP`, auch `a:b`).
  Nicht gelistet: `Terminal=true` (kein Terminal zum Starten), Einträge ohne `Exec` (nur D-Bus-aktivierbar),
  Dateien über 256 KiB, Ordnertiefe über 6, Symlinks auf Ordner (Dateilinks, wie Flatpak/Nix sie anlegen,
  werden gefolgt). `AppEntry.path` ist die `.desktop`-Datei; `LauncherProvider::system_apps()` wählt je System.
  Der Index wird wie unter Windows einmal beim Start gebaut (kein Neuladen zur Laufzeit).
- **4.2 Starten:** `plan_from_file` liest die Datei erneut, `launch_plan` zerlegt `Exec` selbst (Feldwerte
  `\s \n \t \r \\` zuerst, dann Doppelanführungszeichen mit `\" \` \$ \\`, zusätzlich `'...'` und Backslash
  außerhalb von Anführungszeichen, weil viele echte Dateien sie nutzen) und ersetzt Platzhalter **danach**:
  `%f %F %u %U %d %D %n %N %v %m` entfallen (ein Argument nur aus so einem Code verschwindet), `%i` wird
  `--icon <Icon>` oder entfällt, `%c` der Name, `%k` der Dateipfad, `%%` ein Prozentzeichen; unbekannte Codes
  und offene Anführungszeichen sind Fehler. Keine Shell, keine `$`/Glob-/Befehlsersetzung: Name und Pfad mit
  `"`, `$()`, `;` bleiben ein einzelnes Argument (Tests mit feindlichen Namen, auch der Round-Trip der
  eigenen Autostart-Datei). Gestartet wird per `std::process::Command` mit `process_group(0)`, geschlossenen
  Standardströmen und `Path=` als Arbeitsordner (nur wenn er existiert); ein Thread pro App sammelt den
  Exit-Status ein (kein Zombie, Status wird nur geloggt). Zwischenablage: `arboard` (bereits im Projekt-
  Baum, Slint nutzt es für Textfelder), eine Verbindung pro Sitzung im UI-Thread, weil X11 den Inhalt aus
  diesem Prozess ausliefert; nach Ende des Prozesses bleibt er nur mit Clipboard-Manager erhalten.
- **4.3 X11-Hotkey:** `XGrabKey` auf dem Root-Fenster über `x11rb` (reines Rust, kein libxcb), je einmal pro
  Caps-Lock-/Num-Lock-Zustand (4 Varianten, Num-Lock-/Alt-/Super-Bit aus `GetModifierMapping` statt fester
  Annahme, Fallback `Mod2`/`Mod1`/`Mod4`); Keycode aus `GetKeyboardMapping` bei jeder Registrierung (Gruppe 1
  zuerst, dann andere Gruppen). Alle Varianten oder keine: schlägt eine fehl, werden die erfolgreichen wieder
  freigegeben. `BadAccess` = `HotkeyError::Conflict`, andere X11-Fehler `Other(<Fehlercode>)`, fehlender
  Schlüssel auf der Tastatur `Other(1)`. Ohne X-Server (Wayland ohne XWayland, kein `DISPLAY`) liefert
  `SystemHotkey::new` das neue `HotkeyError::Unavailable`/`HotkeyStatus::Unavailable` mit Hinweis "kein
  X11-Server erreichbar (unter Wayland wird XWayland benötigt)", nie eine Panik und nie ein Balloon.
  Threading: eine Verbindung (x11rb erlaubt Anfragen und `wait_for_event` aus mehreren Threads), der UI-Thread
  greift/gibt frei und wertet die Antworten aus, ein Ereignis-Thread wartet nur auf `KeyPress` und reicht
  per `slint::invoke_from_event_loop` an den UI-Thread weiter, wo der (nicht `Send`) Handler per
  `thread_local` liegt. Beenden: `Drop` gibt frei, sendet eine `ClientMessage` an ein unsichtbares
  Hilfsfenster (leere Event-Maske geht an den eigenen Client), wartet bis 2 s auf den Thread und joint ihn;
  hängt er, wird er freigegeben (Verbindung schließt mit dem Prozess, der Server räumt Grabs auf). Auto-Repeat:
  XKB "detectable auto-repeat" (optional) plus Zeitfilter von 150 ms in `RepeatFilter`. Der NexSearch-Schalter
  (`hotkey_sync.rs`, `search_enabled`) läuft unverändert über `HotkeyManager<SystemHotkey>`: aus = `unregister`
  (Grabs weg, Fenster schließt), an = `register`; zusätzliche Tests mit "Backend nicht verfügbar".
- **4.4 Platzierung:** Cursor per `XQueryPointer`, Arbeitsbereich aus `_NET_WORKAREA` des Desktops
  `_NET_CURRENT_DESKTOP`, auf den Monitor zugeschnitten (`_NET_WORKAREA` hat keinen Wert pro Monitor: ein
  Panel nur an einem Monitor kann den Rand des anderen mit abschneiden); Monitore, Position und Skalierung
  aus winit. Cursor außerhalb aller Monitore: der nächste; ohne Cursor (kein X) der Primärmonitor, dann der
  erste. Die X-Verbindung bleibt pro Sitzung bestehen und wird bei einem Fehler verworfen. `window_bounds`
  (Windows-Rechenkern) wird unverändert genutzt.
- **Offene Punkte aus Phase 3, erledigt:**
  1. *Standard-Hotkey:* Linux-Standard ist **Super+Leertaste**, zweite Wahl Strg+Leertaste. `SearchHotkey`
     hat `SuperSpace`/`CtrlSpace` (`super_space`, `ctrl_space`); `SearchHotkey::ALL` ist je System
     (`WINDOWS` = 3 Einträge, Reihenfolge und Standard `AltSpace` unverändert; `LINUX` = 5, erster Eintrag ist
     der Standard). Alte Dateien bleiben lesbar: alle drei alten Werte gelten auf beiden Systemen, ein Wert,
     den das System nicht anbietet (`super_space` unter Windows), wird zum Standard. Begründung gegen
     Strg+Leertaste als Standard: ein globaler Grab nimmt es allen Programmen weg (Autovervollständigung in
     IDEs, Eingabemethoden), Super+Leertaste nimmt keiner Anwendung etwas weg. Risiko: GNOME belegt
     Super+Leertaste für den Eingabequellen-Wechsel; dann meldet die App den Konflikt (Hinweis, Balloon beim
     Start) und die Auswahl bietet Strg+Leertaste. Falls das auf Ubuntu die Regel ist, sollte der Standard
     dort Strg+Leertaste werden (Handtest 4).
  2. *Wortlaut:* `UiStrings` hat `autostart_command`, `autostart_aliases` und `hotkey_owner`; Windows
     unverändert ("Toggle start with Windows", "start with windows", "windows-start", "PowerToys Run"), Linux
     "Toggle start at login", "start at login", "login-start", "Tastenkürzel des Desktops". Der Fehlercode 1409
     steht nur noch unter Windows in Log und Meldung. Das Tray-Menü bleibt Phase 5.
  3. *winit-Backend:* **kein `WINIT_UNIX_BACKEND`, auch kein Eintrag im Autostart-`Exec`.** Belege: das
     Lockfile hat `winit 0.30.13` (über Slint 1.18.1); `winit-0.30.13/src/changelog/v0.29.md:134`: "`WINIT_UNIX_BACKEND`
     was removed in favor of standard `WAYLAND_DISPLAY` and `DISPLAY` variables", und
     `src/platform_impl/linux/mod.rs` (`EventLoop::new`) liest nur `WAYLAND_DISPLAY`/`WAYLAND_SOCKET` (zuerst,
     "Wayland first because of X11 could be present under Wayland as well") und `DISPLAY`; die Variable aus
     Entscheidung 1 wirkt also nicht. Der Ersatz per Umgebung (`env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET
     <exe>`) wäre ein Wrapper im `Exec` und würde nur den Autostart treffen, nicht Menü-Eintrag oder Terminal.
     Sauberer und gewählt: **im Prozess vor dem Start der Event-Loop** `EventLoopBuilderExtX11::with_x11()`
     über `BackendSelector::with_winit_event_loop_builder` (`slint::winit_030`, Feature `unstable-winit-030` ist
     schon an; `main.rs::x11_event_loop_builder`). Das gilt für jeden Startweg, ändert die Umgebung der
     gestarteten Apps nicht (Wayland-Apps behalten `WAYLAND_DISPLAY`) und braucht keine Quoting-Regeln im
     `Exec`. Es wird nur erzwungen, wenn `DISPLAY` gesetzt ist (`platform::force_x11`, getestet); ohne X-Server
     bleibt winits Standard und der Hotkey meldet "nicht verfügbar". Der Autostart-`Exec` bleibt `"<exe>"
     --background`. Slint erzwingt selbst X11 nur unter WSL.
- **Neue Abhängigkeiten (nur `[target.'cfg(target_os = "linux")'.dependencies]`, kein neues Paket im
  Lockfile, nur zwei Einträge bei `nexpanel`):** `x11rb 0.13` (`default-features = false`, Feature `xkb`; reines
  Rust, schon über winit im Baum, Grab, Pointer, Arbeitsbereich ohne System-Lib), `arboard 3`
  (`default-features = false`, `wayland-data-control`; schon über Slint im Baum, Zwischenablage mit
  X11- und Wayland-Zugang ohne eigene Implementierung; ohne das Standardfeature `image-data`).
- Abweichungen vom Plan: Backends heißen `linux.rs` (nicht `x11.rs`), weil Wayland/Portal (Phase 8) dieselbe
  Datei teilen soll; `Exec`-Env-Variable entfällt (siehe 3); neues `HotkeyError::Unavailable`; `UiStrings`
  um drei Felder erweitert; `Area` bekam `PartialEq`/`Eq`.
- Offen für Phase 5 und später: (1) `XInfo` (Cursor, `_NET_WORKAREA`) liegt privat in `search_window/linux.rs`;
  5.3 (Popup-Position) soll es nach `platform/` heben und `placement` mitnutzen. (2) Der Hotkey reagiert nicht
  auf Layout-Wechsel (`MappingNotify`) und greift keine Scroll-Lock-/Mod5-Zustände; nach einem Layoutwechsel
  hilft Aus/An im Schalter. (3) Native Wayland-Sitzung ohne XWayland: kein Hotkey (Phase 8, Portal). (4) Kein
  Icon im Suchfenster (Index kennt `Icon`, Anzeige nutzt weiter das Glyph). (5) `Terminal=true`-Apps fehlen im
  Index. (6) `wait_for_process_exit`, `SystemNotifier`, Tray und Popup bleiben Attrappen bis Phase 5.
- Handtests unter Linux (**nicht ausgeführt**, nur Windows-Host verfügbar):
  1. Index: Suche nach einer installierten App (z. B. "firefox", ein Teil eines deutschen Namens bei
     `LANG=de_DE.UTF-8`) zeigt sie; `NoDisplay`-Einträge und Terminal-Apps (`htop`) fehlen; eine
     Datei in `~/.local/share/applications` mit `Hidden=true` und gleichem Namen wie ein System-Eintrag
     blendet diesen aus.
  2. Starten (Enter): die App öffnet sich, überlebt das Beenden von NexPanel; ein Eintrag mit Leerzeichen und
     Anführungszeichen im `Exec`-Pfad, mit `%U`/`%F` und mit `Path=` startet; ein Eintrag mit kaputtem `Exec`
     (`Exec=foo "bar`) zeigt keinen Absturz, nur einen Log-Eintrag; `ps -o stat` zeigt keine Zombies.
  3. Zwischenablage: Rechenergebnis (`2+2`) mit Enter kopieren, in einem anderen Programm einfügen; auch mit
     Wayland-Sitzung/XWayland und nach dem Schließen des Suchfensters.
  4. Hotkey (X11-Sitzung): Standard Super+Leertaste öffnet/schließt die Suche, mit Num Lock an/aus und Caps Lock
     an; Taste gedrückt halten flackert nicht. Auf Ubuntu/GNOME prüfen, ob Super+Leertaste (Eingabequellen)
     belegt ist: dann Hinweis "bereits belegt" und Wechsel auf Strg+Leertaste im Dropdown, Standard
     gegebenenfalls ändern. Strg+Alt+Leertaste und Alt+Leertaste wählen: Konflikt-Hinweis wo der Desktop sie
     belegt. Konflikt mit einem anderen Programm testen, das dieselbe
     Kombination greift (z. B. `xbindkeys`): die App meldet "bereits belegt".
  5. Schalter: NexSearch aus: Taste ist frei (anderes Programm kann sie belegen, Suchfenster schließt), an:
     wieder belegt; wiederholt umschalten ohne Hänger; "Beenden" endet zügig, im Log kein "Hotkey-Thread
     beendet sich nicht".
  6. Wayland-Sitzung mit XWayland (GNOME/KDE): das Fenster läuft unter XWayland (`xlsclients` nennt es), der
     Hotkey greift nur, solange ein X11-Fenster Fokus hat (erwartet). `env -u DISPLAY nexpanel`: Einstellungen
     zeigen "nicht verfügbar: kein X11-Server erreichbar (unter Wayland wird XWayland benötigt)", kein
     Absturz, kein Balloon.
  7. Platzierung: zwei Monitore mit verschiedener Skalierung, Mauszeiger auf dem zweiten: Suchfenster mittig
     darauf, Position Mitte/Oben, GNOME-Leiste/KDE-Panel werden nicht überdeckt.
  8. Alte Einstellungen: `"search_hotkey": "alt_space"` bleibt Alt+Leertaste und wird bei Konflikt gemeldet;
     eine Datei ohne den Schlüssel startet mit Super+Leertaste.

### 3.5 Phase 5: Tray und Popup

| # | Commit | Inhalt | Aufw. |
|---|---|---|---|
| 5.1 | `feat(linux): status notifier tray` | `ksni`-Host: Icon, Menü (Öffnen, Einstellungen, Autostart, Beenden), Events per Channel in den UI-Thread | M-L |
| 5.2 | `feat(linux): notifications` | `org.freedesktop.Notifications`, Klick → `NotificationClicked` | S-M |
| 5.3 | `feat(linux): popup placement` | Position aus `Activate(x,y)`/Cursor + `_NET_WORKAREA`, Fallback Ecke des Primärmonitors; XWayland-Pfad | M |
| 5.4 | `feat(linux): resume and display events` | logind `PrepareForSleep`, RandR/Polling → `Resumed`/`DisplayChange` | S-M |
| 5.5 | `feat(linux): focus-close behavior` | Blur-Logik auf Mutter/KWin testen, ggf. `is_foreground`-Ersatz | M |

#### Ergebnis Phase 5 (2026-12-09)

- Commits: `fix(linux): fuzzy command test independent of the autostart alias` (CI-Fix, siehe unten),
  `refactor(linux): share X11 pointer and work area query in platform`, `feat(linux): tray icon sizes 48 and
  64 px`, `feat(linux): platform specific tray menu wording`, `feat(linux): wait for a process to exit`,
  `feat(linux): popup placement` (5.3), `feat(linux): status notifier tray` (5.1, dazu der Resume-Teil von
  5.4), `feat(linux): notifications` (5.2). Windows: `cargo fmt --check`, `clippy --all-targets -D warnings`,
  `cargo test -p nexpanel` grün (457 + 15 Tests, vorher 428 + 15). Linux-Cross-`check` und `clippy
  --all-targets -D warnings` (pkg-config-Stub) sauber. Die Linux-Tests laufen nur im CI-Job `desktop-linux`
  und sind lokal nicht ausgeführt.
- **CI-Befund zu `docs: record phase 4 results` (7e8669e):** Windows und Website grün, Linux rot. Ein Test:
  `nexsearch::commands::tests::fuzzy_subsequence` erwartete für "stg" nur den Einstellungen-Befehl; "stg" ist
  auch Teilfolge des Linux-Alias "start at login", also kam `ToggleAutostart` dazu. Reiner Testfehler, kein
  Produktfehler; der Test nutzt jetzt "stngs" (nur "settings" passt, auf beiden Systemen).
- **Tray (5.1):** `tray/linux.rs`, StatusNotifierItem über `ksni` (zbus, ohne GTK/libappindicator) mit
  dbusmenu-Kontextmenü in der Reihenfolge des Windows-Menüs (Öffnen, Einstellungen, Autostart mit Haken,
  Beenden). Linksklick (`Activate`) = `TrayEvent::Toggle`, Menüeinträge = `Open`/`Settings`/`ToggleAutostart`/
  `Quit`, Benachrichtigungsklick = `NotificationClicked`, Aufwachen = `Resumed`: derselbe neutrale
  `TrayEvent`-Kanal wie unter Windows. Der Dienst läuft im Thread `nexpanel-tray`; seine Rückrufe schicken die
  Ereignisse per `slint::invoke_from_event_loop` in den UI-Thread (`tray/linux_bridge.rs`), wo der nicht
  `Send`-fähige Handler aus `TrayHost::new` liegt (Muster wie beim Hotkey). Der Haken im Menü wird in
  `menu_about_to_show` aus dem UI-Thread gelesen (höchstens 250 ms Wartezeit, sonst der letzte Wert); ein
  Klick auf den Eintrag kippt ihn sofort. `Drop` sendet das Stoppsignal, der Thread ruft `Handle::shutdown` und
  wird mit 2 s Grenze gejoint (sonst freigegeben, mit Log). Das Icon kommt als `IconPixmap` (ARGB32, alle
  sechs Größen, der Host wählt), kein Theme-Name.
- **Ohne Tray bedienbar:** `TrayHost::new` schlägt unter Linux nie fehl. Ohne Sitzungsbus (`spawn` meldet
  einen Fehler) oder ohne `org.kde.StatusNotifierWatcher` (vanilla GNOME) wird gewarnt und die App läuft
  weiter; `assume_sni_available(true)` hält den Dienst am Leben, das Icon erscheint von selbst, sobald ein
  Watcher auftaucht (Erweiterung aktiviert, Shell neu gestartet). Neu `TrayHost::available()` (Windows `true`,
  Stub `false`): ist das Icon unsichtbar, öffnet `main` das Panel beim Start, auch bei `--background`. Der
  zweite Start (`SingleInstance` öffnet das Panel der ersten) und der NexSearch-Hotkey gehen ohnehin.
- **Resume (5.4, nur Teil):** `tray/linux_resume.rs` hört auf logind `PrepareForSleep` (Systembus) und meldet
  `Resumed` bei `false`. Der Thread lebt bis Prozessende (ein blockierender Signal-Iterator ist nicht
  unterbrechbar; nach `Drop` verwirft die Brücke seine Ereignisse). **Display-Wechsel (RandR) bewusst nicht:**
  Entscheidung 4 lässt Hotplug in v1 weg, und der Linux-Display-Worker existiert erst ab Phase 7 (`DisplayChange`
  hätte keinen Empfänger); Phase 7.3.
- **Benachrichtigungen (5.2):** `platform/linux_notify.rs`, `org.freedesktop.Notifications.Notify` über zbus
  (blockierende API, kein `notify-send`, kein `libnotify`). Ein Arbeitsthread hält die Verbindung (Verbindung
  beim ersten Aufruf und nach einem Fehler neu), der UI-Thread wartet höchstens 1,5 s; ohne Bus oder Server
  gibt `notify` `false` zurück und `main` spielt den Alarmton (wie bei Windows mit Fokus-Assistent). Die
  Aktion `default` (Klick auf das Banner) kommt als `ActionInvoked`, ein zweiter Thread vergleicht die ID mit
  der eigenen und meldet `NotificationClicked`. Ein zweiter Timer ersetzt das vorherige Banner
  (`replaces_id`). Hinweise `desktop-entry=nexpanel` und `sound-name=alarm-clock-elapsed`. Rein und getestet
  (`platform/notification.rs`): Argumente, Steuerzeichen entfernen, Klick-Entscheidung.
- **Popup-Platzierung (5.3):** `XInfo`/`_NET_WORKAREA`/Zeigerabfrage liegen jetzt in `platform/x11.rs`, die reinen
  Entscheidungen in `platform/placement.rs` (vorher `search_window/placement.rs`); Suchfenster und Popup teilen
  beides. `platform::position` ankert am Klickpunkt von `Activate(x, y)` (gültig 2 s, (0, 0) = unbekannt), sonst
  am Zeiger, sonst in der Ecke des Primärmonitors neben dem Panel (Arbeitsbereich oben kleiner = oben rechts,
  sonst unten rechts). Der Ankerpunkt bleibt, solange das Fenster sichtbar ist (die Funktion läuft mehrfach
  pro Öffnen). Die Berechnung selbst ist `popup_bounds_at` mit `Anchor::Point`, unverändert von Windows. In
  einer Wayland-Sitzung wird der Zeiger nicht benutzt (XWayland sieht ihn über dem Panel nur veraltet), dort
  zählen Klickpunkt und Ecke.
- **Phase-4-Reste:** Tray-Menü-Wortlaut über `UiStrings::tray_autostart` ("Mit Windows starten" unverändert;
  Linux "Bei der Anmeldung starten"); `wait_for_process_exit` pollt `kill(pid, 0)` plus `/proc/<pid>/stat`
  (Zombie = beendet; Schleife und Parser rein und auf allen Systemen getestet; pid 0 und Werte über `i32::MAX`
  blockieren nie); `TRAY_ICON_SIZES` und die eingebetteten PNGs (`platform::TRAY_ICON_PNGS`, jetzt auch von
  Windows genutzt) um 48 und 64 px erweitert. **Windows-Folge:** bei `SM_CXSMICON` ab 40 px (≥ 250 % Skalierung) wird
  nun das 48-px-Icon statt dem 32-px-Icon gewählt (beide aus derselben Vorlage). Die neuen PNGs sind aus
  `tray-32.png` hochskaliert (bikubisch), eine größere Vorlage gibt es nicht; mit einer Vektorquelle in 9.3 ersetzen.
- **Neue Abhängigkeiten** (nur `[target.'cfg(target_os = "linux")'.dependencies]`, alle reines Rust):
  `ksni 0.3` (`default-features = false`, Features `async-io` und `blocking`) und `zbus 5` (`default-features =
  false`, `async-io`, `blocking-api`; schon im Baum über die Barrierefreiheit von Slint, jetzt direkt gelistet).
  Neu im Lockfile: `ksni`, `arc-swap`, `crossbeam-queue`, `pastey`, `task-local`; `async-io`/`async-executor`
  teilen sich ksni, zbus und accesskit. Begründung: SNI samt dbusmenu selbst zu schreiben wäre ein Vielfaches
  (Entscheidung 6); `tray-icon` zieht GTK. zbus direkt statt `notify-rust`/`libnotify`, weil die
  Benachrichtigung nur einen Aufruf und ein Signal braucht und das Klick-Signal ohnehin eine Verbindung
  verlangt. **CI-apt-Liste unverändert:** keine neue System-Bibliothek (kein `libdbus`, zbus spricht den Socket
  direkt).
- **5.5 (Fokus/Blur):** kein Code. `is_foreground` bleibt `true`, `tray_pressed` `false` (SNI gibt kein
  Icon-Rechteck). Das Verhalten "Klick auf das Icon bei offenem Popup" hängt daher an der Zeitnahme des
  Zustandsautomaten (`BLUR_FALLBACK_MS` = 250 ms zwischen Blur und Toggle); ob KWin/Mutter den Klick schnell
  genug liefern, zeigt nur der Handtest 7. Falls nicht, wäre der Ersatz ein Zeitfenster nach `Activate`
  (Phase 6+).
- Abweichungen: (1) 5.4 nur Resume, kein Display-Ereignis (s. o.). (2) `TrayHost::new` hat unter Linux nie
  `Err` (Plan: Start abbrechen wie unter Windows), wegen "App muss bedienbar bleiben". (3) `Notifier` ist
  weiter ein reiner Trait um `SystemNotifier`, `tray::notify` auf Linux ruft ihn auf (nicht umgekehrt). (4)
  `search_window/placement.rs` ist nach `platform/placement.rs` gezogen (Rechenkern und Tests unverändert,
  neu dazu `select`, `usable_click`, `anchor_point`, `corner_point`).
- Offen für Phase 6 und später: (1) `Activate(x, y)` von KDE sind logische Koordinaten, die unter X11/XWayland
  mit Skalierung ungleich 1 nicht zu den physischen Monitorwerten passen (ungeprüft; die Klemmung hält das
  Popup im Arbeitsbereich); die AppIndicator-Erweiterung von GNOME liefert vermutlich (0, 0) und damit die Ecke
  oben rechts. (2) Ob GNOMEs AppIndicator den Linksklick als `Activate` weitergibt oder das Menü öffnet
  (`MENU_ON_ACTIVATE` ist aus), ist ungeprüft. (3) Das Banner zeigt ohne installierte `nexpanel.desktop` ein
  generisches Icon (Phase 9.3, ebenso `Icon=` im Autostart). (4) Kein Display-Hotplug (7.3), kein
  `MappingNotify` beim Hotkey. (5) Die PNGs 48/64 px sind hochskaliert. (6) `is_foreground`-Ersatz und
  Klick-Race bei geöffnetem Popup nach Handtest 7. (7) Die Threads `nexpanel-notify`, `-notify-clicks` und
  `-resume` enden erst mit dem Prozess.
- Handtests unter Linux (**nicht ausgeführt**, nur Windows-Host verfügbar):
  1. Ubuntu 24.04 (GNOME, AppIndicator-Erweiterung an) und KDE Plasma 6: Icon erscheint, ist scharf (auch
     bei 200 % Skalierung), Tooltip "NexPanel – Systemsteuerung". Rechtsklick: Öffnen, Einstellungen,
     "Bei der Anmeldung starten" mit Haken passend zur Einstellung, Beenden; jeder Eintrag tut, was er soll.
  2. Haken: in den Einstellungen "Bei der Anmeldung starten" umschalten, Menü neu öffnen: Haken stimmt; im Menü
     anklicken: Einstellung und Haken ändern sich, `~/.config/autostart/nexpanel.desktop` entsteht/verschwindet.
  3. Linksklick: Popup öffnet sich an der Klickstelle (Panel unten und oben, zwei Monitore mit verschiedener
     Skalierung, Klick auf dem zweiten), liegt im Arbeitsbereich, deckt das Panel nicht ab; erneuter Klick
     schließt es; Esc schließt es. GNOME-Wayland-Sitzung (XWayland): Popup erscheint in der Ecke oben rechts.
  4. Vanilla-GNOME ohne AppIndicator-Erweiterung (oder `gnome-extensions disable`): kein Icon, im Log "Kein
     StatusNotifierWatcher", das Panel öffnet sich beim Start, auch mit `--background`; Erweiterung aktivieren:
     das Icon erscheint ohne Neustart. Zweiter Start öffnet das Panel. `env -u DBUS_SESSION_BUS_ADDRESS nexpanel`:
     Warnung im Log, kein Absturz.
  5. Beenden über das Menü: Prozess endet zügig (kein "Tray-Thread beendet sich nicht" im Log); Icon
     verschwindet; zweimal hintereinander starten/beenden ohne Rest.
  6. Timer von 5 s ablaufen lassen: Banner "Timer abgelaufen", Klick darauf öffnet das Panel auf dem Timer-Tab;
     zweiter Ablauf ersetzt das Banner; ohne Benachrichtigungsdienst (`systemctl --user stop` des Dienstes
     bzw. Bus entfernen) kommt der Alarmton.
  7. Popup offen, Klick auf das Tray-Icon: schließt (nicht "schließt und öffnet sofort wieder"), unter KDE und
     GNOME. Klick außerhalb schließt das Popup ebenfalls (Blur).
  8. `systemctl suspend`, Timer läuft über das Standby-Ende: nach dem Aufwachen im Log ein `Resumed`-Prüflauf,
     Timer korrekt.
  9. Neustart der Shell (GNOME unter X11 `Alt+F2`, `r`; KDE `plasmashell --replace`): Icon kommt zurück.
  10. Zweiter Monitor getrennt/angeschlossen: kein Absturz (Display-Ereignisse sind in v1 aus).

### 3.6 Phase 6 bis 9

| Phase | Inhalt | Aufw. |
|---|---|---|
| 6 Audio | 6.1 `libpulse`-Wrapper (Master, Lautstärke, Mute), 6.2 Sink-Inputs gruppiert pro App + Icons, 6.3 Abonnements statt Polling, 6.4 Pegelmeter (Peak-Stream) | L |
| 7 Display | 7.1 Backlight (sysfs lesen, logind schreiben), 7.2 DDC/CI per `ddc-hi`/`ddcutil`, 7.3 Hotplug | M + L |
| 8 Ergänzungen | 8.1 GPU/VRAM (AMD sysfs, NVML), 8.2 Wayland-Hotkey über Portal, 8.3 Wayland-Positionierung (layer-shell oder Hinweis) | M-L |
| 9 Release | 9.1 `package-linux.sh` + Tarball/`.deb`, 9.2 Release-Workflow, 9.3 `.desktop` + Icons, 9.4 Docs (`docs/setup.md`), 9.5 optional: Linux-Updater (`ureq`, tar.gz, ELF-Prüfung, Pfadvergleich) | M-L |

Gesamtschätzung grob: Phase 1-3 etwa 1 Woche, Phase 4-5 etwa 2 Wochen, Phase 6-7 etwa 2-3 Wochen,
Phase 8-9 etwa 1-2 Wochen. Das MVP (Tray, Panel, Audio, Backlight, NexSearch auf X11) liegt nach Phase 7.

### Stand v1 (2026-12-09)

Phasen 1 bis 7 und 9 sind auf `feat/linux-support` zusammengeführt, `main` (0.3.0) ist eingemergt. Die Ergebnisse der
zuletzt eingeflossenen Phasen stehen in eigenen Dateien: `linux-phase6-results.md` (Audio über `libpulse`, folgt dem
Standardgerät, keine Geräteliste), `linux-phase7-results.md` (Display: nur Laptop-Backlight über sysfs/logind, kein
DDC/CI, kein Hotplug) und `linux-phase9-results.md` (Tarball, `.deb`, Release-Job, `.desktop` und Icons).

- **Phase 8 ist nicht in v1:** keine GPU/VRAM-Anzeige, kein Wayland-Hotkey über das Portal, keine native
  Wayland-Positionierung (v1 läuft immer über X11/XWayland, Entscheidung 1 und 4).
- **Integration:** `libpulse-dev` steht in der apt-Liste von `ci.yml` und `release.yml` (Job `release-linux`);
  `libpulse0` steht in `[package.metadata.deb] depends`. `services::audio` und `services::display` tragen kein
  `allow(dead_code)` mehr. Autostart-Zustand aus `main` (`AutostartState`, Hinweis bei Sperre im Task-Manager) läuft
  über `Autostart::state()`; die Linux-Backends nutzen den Standard (An/Aus).
- **Offene Handtests (nichts davon lief bisher auf echtem Linux, nur Cross-Check/Clippy und die plattformneutralen
  Tests):** Audio (Phase 6, Punkte 1 bis 4 dort), Backlight auf einem Laptop (Phase 7, Punkt 6), Tarball und `.deb`
  auf Ubuntu 24.04 sowie das Banner-Icon (Phase 9, Handtests), außerdem Tray unter GNOME/KDE und Hotkey/Popup-Position
  auf X11 und unter XWayland (Ergebnisse Phase 4 und 5). Die Linux-Rust-Tests laufen erst im CI-Job `desktop-linux`.

## 4. Offene Entscheidungen (mit Empfehlung)

| # | Frage | Empfehlung |
|---|---|---|
| 1 | **X11 vs. Wayland, was zuerst?** | X11 und XWayland zuerst: Positionierung, Cursor, `XGrabKey` funktionieren. Unter Wayland-Sitzungen XWayland erzwingen (winit-Backend X11, z. B. `WINIT_UNIX_BACKEND=x11` im `.desktop`-`Exec`). Natives Wayland erst Phase 8 (Hotkey per Portal; Popup-Position bleibt Kompromiss). Achtung: `XGrabKey` unter Wayland greift nur, wenn ein X-Fenster Fokus hat |
| 2 | **Ziel-Distro/Desktop?** | Ubuntu 24.04 LTS (GNOME, AppIndicator-Extension liegt bei) und KDE Plasma 6 (Fedora/Arch/Kubuntu). Vanilla-GNOME ohne Extension zeigt keinen Tray: dokumentieren, nicht lösen. Build-Basis `ubuntu-22.04` erwägen, damit das Binary ältere glibc-Versionen bedient |
| 3 | **Packaging-Format?** | v1: `.tar.gz` + `install.sh` (per-User unter `~/.local`) und `.deb` (`cargo-deb`). AppImage später. **Kein Flatpak** zuerst: Sandbox erschwert DDC (`/dev/i2c`), Tray und Autostart |
| 4 | **Welche Features in v1 weglassen?** | Auto-Updater (Paketmanager/manuell), GPU-/VRAM-Anzeige, DDC/CI externer Monitore (nur Laptop-Backlight in v1, DDC in Phase 7b), Wayland-Hotkey, Display-Hotplug-Events. Behalten: Tray, Panel, Audio (inkl. pro-App), NexSearch mit `.desktop`-Index, Autostart, Timer/Stoppuhr, CPU/RAM |
| 5 | **Audio-Backend?** | `libpulse-binding` (funktioniert auf PulseAudio und PipeWire). Kosten: System-Lib `libpulse` zur Build- und Laufzeit. Rein-Rust-Client wäre pflegeärmer beim Linken, ist aber weniger erprobt (ungeprüft) |
| 6 | **Tray-Bibliothek?** | `ksni` (SNI über zbus, kein GTK). Nicht `tray-icon` (zieht GTK/libappindicator). zbus ist mit Slint schon im Baum |
| 7 | **Hotkey-Standard** | Unter Linux nicht `Alt+Leertaste` (Fenstermenü in GNOME/KDE): `Super+Leertaste` oder `Strg+Leertaste` als Standard. Config-Enum entsprechend erweitern (`WinAltSpace` per Alias erhalten) |
| 8 | **Code-Struktur** | Weiter ein Crate mit `platform/`-Modulen (Abschnitt 2.2), kein Aufspalten in Workspace-Crates, bis ein Grund auftaucht (Build-Zeit, Lizenz) |
| 9 | **CI-Strenge** | Linux-Job ab Phase 1 verpflichtend (check, clippy `-D warnings`, test), `fmt` bleibt im Windows-Job |
| 10 | **Settings-Kompatibilität** | Gleiches `settings.json`-Schema, nur anderer Ablageort (XDG). Kein Import aus Windows nötig |
| 11 | **Sprache der UI** | Weiter deutsch; Linux-spezifische Begriffe ("Anmeldung" statt "Windows") per Rust-Property. Mehrsprachigkeit separat |
| 12 | **Updater später?** | Nur wenn Tarball-Distribution bleibt. Bei `.deb`/Repo übernimmt der Paketmanager; dann Updater-UI unter Linux dauerhaft ausblenden |

## 4a. Entscheidungen (2026-12-08)

Der Nutzer hat am 2026-12-08 alle Empfehlungen aus Abschnitt 4 übernommen. Verbindlich:

| # | Entscheidung |
|---|---|
| 1 | v1 zuerst X11 und XWayland (unter Wayland-Sitzungen XWayland erzwingen; umgesetzt im Prozess statt per `WINIT_UNIX_BACKEND`, das winit 0.30 nicht kennt, siehe Ergebnis Phase 4). Natives Wayland später (Phase 8). |
| 2 | Ziel: Ubuntu 24.04 LTS (GNOME mit AppIndicator-Extension) und KDE Plasma 6. |
| 3 | Packaging v1: `.tar.gz` (mit `install.sh`) und `.deb`. Kein Flatpak, kein AppImage zuerst. |
| 4 | In v1 weggelassen: Auto-Updater, GPU/VRAM-Anzeige, DDC/CI externer Monitore (nur Backlight), Wayland-Hotkey, Display-Hotplug. |
| 5 | Audio über `libpulse-binding` (PulseAudio und PipeWire-Pulse). |
| 6 | Tray über `ksni` (StatusNotifierItem), nicht `tray-icon`. |
| 7 | Hotkey-Standard unter Linux nicht `Alt+Leertaste` (Fenstermenü in GNOME/KDE); `Super+Leertaste` oder `Strg+Leertaste`. |
| 8 | Ein Crate mit `platform/`-Modulen und `cfg(target_os = "linux")` (Abschnitt 2.2), kein Aufspalten in Workspace-Crates. |
| 9 | Linux-CI-Job ab Phase 1 verpflichtend (check, clippy `-D warnings`, test); `fmt` bleibt im Windows-Job. |
| 10-12 | Wie in Abschnitt 4 empfohlen: gleiches `settings.json`-Schema mit XDG-Ablageort, UI weiter deutsch, Updater unter Linux in v1 aus. |

## 5. Risiken

- **Tray auf GNOME ohne Extension:** App läuft, aber unsichtbar bedienbar nur per Hotkey. Mindestens ein Hinweis, besser ein Fallback (Fenster beim Start zeigen, wenn kein SNI-Watcher auf dem Bus steht).
- **Wayland-Positionierung:** kein Client-API für Fensterposition; ohne XWayland sitzt das Popup an einer vom Compositor gewählten Stelle.
- **Fokusverhalten:** Blur-Schließen (`main.rs:555`) kann unter Mutter/KWin anders auslösen als unter Windows; Race mit Tray-Klick braucht neue Tests.
- **Audio-Pegelmeter:** Pro-App-Pegel unter PulseAudio erfordert pro Stream einen Monitor-Stream, deutlich aufwendiger als `IAudioMeterInformation`; kann in v1 entfallen (`meter.rs` ist pur).
- **DDC/CI-Berechtigungen:** `/dev/i2c-*` normalerweise nur für root/Gruppe `i2c`; ohne udev-Regel kein Schreiben.
- **Unverifizierte Annahmen:** "Crate kompiliert schon" und alle Aussagen zu Portal-Versionen, winit-Fensterattributen und Crate-Eigenschaften sind ungeprüft, bis der Linux-CI-Job läuft.
