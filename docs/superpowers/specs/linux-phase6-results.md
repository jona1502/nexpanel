# Linux-Port, Phase 6 (Audio): Ergebnis

Stand 2026-12-09, Branch `feat/linux-phase6-audio` (Basis `23e172b`). Zur Übernahme in den Abschnitt
"Ergebnis Phase 6" des Analyse-Dokuments `2026-12-08-linux-support-analysis.md` (bewusst eigene Datei,
damit parallele Phasen nicht konfliktieren).

## Commits

- `feat(linux): pure logic of the pulseaudio audio backend`: `services/audio/pulse.rs`, plattformneutral
  und mit Tests (kein `libpulse`-Typ), dazu der Haken `Backend::set_metering` (Windows und Stub: leer).
- `feat(linux): pulseaudio audio backend`: `services/audio/linux.rs`, Abhängigkeit `libpulse-binding`,
  `libpulse-dev` in der CI-Liste, `allow(dead_code)` auf `services::audio` entfernt.

## Was es kann (Gegenstück zum Windows-Backend)

Die Windows-Oberfläche kennt: Standardgerät mit Master-Lautstärke und Mute, Sitzungen pro Anwendung
(Lautstärke, Mute, Icon), Gerätename, Pegelmeter pro Zeile. Genau das gibt es jetzt unter Linux
(`linux.rs`, Muster `mod.rs`/`windows.rs`/`stub.rs`, eingebunden per
`#[cfg(target_os = "linux")] #[path = "linux.rs"] mod native;`).

- **Gerät (6.1):** `@DEFAULT_SINK@` über `get_sink_info_by_name`: Name, Beschreibung (= Gerätename im
  Panel), Lautstärke (Maximum der Kanäle, 100 % = `PA_VOLUME_NORM`, darüber zeigt der Regler 100), Mute.
  Schreiben: `set_sink_volume_by_index` mit `ChannelVolumes::scale` (die Balance zwischen den Kanälen bleibt),
  `set_sink_mute_by_index`. Es gibt wie unter Windows **keine Geräteliste und keinen Gerätewechsel** (die
  gemeinsame UI und `AudioSnapshot` kennen nur das Standardgerät); gewechselt wird in den
  Systemeinstellungen, das Backend folgt dem neuen Standard.
- **Sitzungen (6.2):** `get_sink_input_info_list`, nur Streams auf dem Standardgerät (wie der
  Windows-Standardendpunkt) und mit Lautstärkeregler (`has_volume`). Gruppiert pro Anwendung über das
  bestehende `groups()`: Schlüssel `application.process.binary` (sonst `application.name`, sonst Stream-Index),
  Name `application.name`. `media.role=event` bildet die Zeile "Systemsounds". Mehrere Streams einer
  Anwendung (Firefox-Tabs) sind eine Zeile, ein Schreibzugriff trifft alle. Icons: `application.icon_name`,
  sonst Binary-/Anwendungsname; gesucht wird PNG in `hicolor/{48,64,128,256,32}` und `pixmaps` unter
  `$XDG_DATA_HOME` und `$XDG_DATA_DIRS`, höchstens 1 MiB und 256 px, Ergebnis (auch Misserfolg) pro Name
  zwischengespeichert. Ohne Treffer zeigt die UI die Buchstabenkachel wie bei Windows.
- **Ereignisse statt Polling (6.3):** `subscribe(SINK | SINK_INPUT | SERVER)`; die Zuordnung zu
  `AudioChange` ist rein (`pulse::change_for`): Server und Sink neu/entfernt = `Device` (alles neu lesen),
  Sink geändert = `Endpoint`, Stream neu/entfernt = `Sessions`, Stream geändert = `SessionValues`. Die
  Rückrufe laufen im libpulse-Thread und senden nur `AudioCommand::Changed`; Entprellung, Aktiv-Gating und
  30-s-Sicherheitsnetz bleiben im gemeinsamen Worker. Fällt eine bestehende Verbindung aus (Server
  beendet), kommt genau ein `Device`-Ereignis (nicht pro fehlgeschlagenem Versuch).
- **Pegelmeter (6.4):** pro Stream ein Aufnahme-Stream (`F32`, mono, 25 Hz, `PEAK_DETECT | DONT_MOVE |
  ADJUST_LATENCY`, `set_monitor_stream(<Stream-Index>)` auf dem Monitor des Standardgeräts, wie pavucontrol).
  Der Lesepuffer liefert den Spitzenwert in eine atomare Zelle (`PeakCell`, Maximum bis zum Abholen), der
  Worker holt ihn im 40-ms-Takt; `PeakReader` hält den letzten Wert 150 ms (Jitter) und meldet danach 0
  (pausierter Stream). Geglättet, gefärbt und gesendet wird unverändert von `meter.rs` und dem Worker. Die
  Streams laufen nur, solange der Worker misst (Audio-Tab sichtbar, Panel aktiv): neu `Backend::set_metering`,
  vom Worker bei jedem Wechsel gerufen (Windows: leer, dort liest `IAudioMeterInformation` auf Abruf).
  Wegfall oder Gerätewechsel stoppt die Streams (`pulse::reconcile`); ein vom Server beendeter Stream wird
  beim nächsten Abgleich neu gestartet.

## Fehler und Threads

- Kein Server erreichbar: `Backend::new` schlägt unter Linux nie fehl. Die Zeile zeigt "Audio-Server
  (PulseAudio/PipeWire) nicht erreichbar: ..." (oder "Kein Standardausgabegerät verfügbar."), jede
  Aktualisierung (Panel öffnen, Aktualisieren, 30-s-Takt) versucht die Verbindung neu. Kein `autospawn`
  (`NOAUTOSPAWN`): ein fehlender Server wird gemeldet, nicht hinter dem Rücken des Nutzers gestartet. Kein
  Panic-Pfad: jede Anfrage hat 2 s Grenze (danach abgebrochen), das Verbinden 3 s.
- Alle libpulse-Objekte leben im Audio-Worker (`nexpanel-audio`), der Threaded Mainloop läuft in libpulses
  eigenem Thread; Zugriff nur unter `Mainloop::lock`. Der Worker wartet nie mit gehaltener Sperre (Antwort
  über `pulse::Slot`, `Condvar` mit Zeitgrenze). `Drop` von `Connection` entfernt die Rückrufe, trennt und
  `stop()` joint libpulses Thread; Meter-Streams werden vorher geschlossen.

## Tests

- Windows: `cargo fmt --all --check` sauber, `cargo clippy --all-targets -- -D warnings` sauber, `cargo test
  -p nexpanel`: 472 + 15 Tests grün (vorher 457 + 15; 15 neu in `audio::pulse`, laufen auf allen Systemen):
  Lautstärke-Mapping (Rundreise 0..=100, Klemmung), Namen/Schlüssel/Icons (`describe`), Gruppierung über das
  echte `groups()` (Firefox-Streams, Systemsounds, anonymer Stream), Ereignis-Zuordnung, Spitzenwert aus
  Bytes (NaN/inf), `PeakCell` (Maximum, leer), `PeakReader` (Halten, Stille), `reconcile`, `Slot`,
  Icon-Kandidaten (Traversal abgelehnt), XDG-Verzeichnisse, Statustext. Kein Test spielt Audio oder ändert
  Lautstärken.
- Linux (Cross, `x86_64-unknown-linux-gnu`, pkg-config-Stub): `cargo check` und `cargo clippy --all-targets
  -D warnings` sauber. Die Linux-Tests laufen nur im CI-Job `desktop-linux` und sind lokal nicht ausgeführt;
  `linux.rs` selbst (libpulse) ist nur kompiliert, nicht gelaufen.
- CI-Befund `23e172b` auf `feat/linux-support`: grün (alle drei Jobs).

## Neue Abhängigkeiten

- Crate (nur `[target.'cfg(target_os = "linux")'.dependencies]`): `libpulse-binding = "2"` (Standard-Features,
  `pa_v8`, d. h. libpulse ab Version 8). Neu im Lockfile: `libpulse-binding`, `libpulse-sys`, `num-derive`,
  `winapi` (+ zwei `winapi-*-gnu`-Stubs; nur Windows-Ziele von libpulse-binding, im Windows-Build dieses
  Projekts nicht gebaut). Begründung: Entscheidung 5; das native Protokoll selbst zu sprechen wäre ein Vielfaches. Es gibt kein reines Rust-Crate für Threaded-Mainloop,
  Introspektion und Peak-Streams.
- System-Bibliothek Build: `libpulse-dev` (`libpulse-sys` linkt `-lpulse`; die `build.rs` fragt pkg-config
  nach `libpulse` und fällt sonst auf `-lpulse` zurück). **CI-apt-Liste ergänzt.**
- System-Bibliothek Laufzeit (**Phase 9, Paketabhängigkeit**): `libpulse0` (Ubuntu 24.04: PulseAudio 16.1).
  Die Bibliothek wird beim Programmstart dynamisch gebunden, fehlt sie, startet die App nicht (jeder
  Ubuntu-Desktop hat sie). Auf Ubuntu 24.04 beantwortet `pipewire-pulse` das Protokoll, kein weiteres Paket.

## Änderungen an gemeinsamen Dateien

- `Cargo.toml` (`apps/desktop/Cargo.toml`): eine Zeile im Linux-Block. `Cargo.lock`: die oben genannten
  Pakete. `.github/workflows/ci.yml`: `libpulse-dev` in der apt-Liste (plus ein Kommentarsatz).
  `main.rs`: unverändert.
- `services/audio/mod.rs`: `mod native` wählt Linux, der Stub gilt für `not(any(windows, linux))`;
  `mod pulse;`; ein Aufruf `backend.set_metering(...)` im Worker; `allow(dead_code)`-Bedingungen von
  `PeakSource`/`group_peaks` auf `not(any(windows, linux))`, `recompute` bleibt Windows-only (Attribut neu).
- `services/mod.rs`: `allow(dead_code)` für `audio` entfernt (für `display` bleibt es bis Phase 7).
- `services/audio/windows.rs`: nur die leere Methode `set_metering`. `stub.rs`: ebenso.

## Abweichungen vom Plan

1. Kein Gerätewechsel und keine Geräteliste: das Windows-Gegenstück hat beides nicht (siehe oben).
2. 6.2/6.4 zeigen nur Streams des Standardgeräts, nicht die auf anderen Ausgängen.
3. Icons nur als PNG; SVG-only-Icons (viele Themes, z. B. Firefox auf Ubuntu) ergeben die Buchstabenkachel.
   Ein SVG-Renderer (`resvg`) wäre eine neue, große Abhängigkeit; in 9.3 mit eigenen Icons neu bewerten.
4. `Backend::set_metering` ist eine Ergänzung der Backend-Schnittstelle (Windows/Stub leer), weil ein
   `&self`-`peaks()` keine Streams starten kann.

## Offen / Handtest

1. Alles an `linux.rs` ist ungeprüft gelaufen: Verbinden, Abonnieren, Schreiben, Pegel. Handtest unter
   Ubuntu 24.04 (PipeWire) und auf einem Reinen-PulseAudio-System: Master-Regler und Mute, zwei Programme
   (Browser, Musik) = zwei Zeilen, Regler wirkt (`pactl list sink-inputs`), Pegelbalken bewegen sich nur
   im Audio-Tab, Stoppen/Pausieren lässt sie fallen.
2. Standardgerät wechseln (Systemeinstellungen, Kopfhörer einstecken): Zeile und Gerätename folgen, Pegel
   laufen weiter. `systemctl --user restart pipewire-pulse` bei offenem Panel: Zeile zeigt kurz den Fehler
   und erholt sich spätestens nach dem 30-s-Takt (ein Ereignis löst sofort die Neuverbindung aus).
3. Ob die Peak-Aufnahme-Streams in GNOME den Mikrofon-Hinweis auslösen (Monitor-Streams sollten es nicht;
   pavucontrol macht dasselbe) und ob PipeWire `PEAK_DETECT` mit `ADJUST_LATENCY` bei 25 Hz so liefert.
4. Streams ohne `application.process.binary` (manche Flatpaks/Sandboxen) gruppieren über den Namen; zwei
   gleichnamige Programme ohne Binary würden eine Zeile teilen.
