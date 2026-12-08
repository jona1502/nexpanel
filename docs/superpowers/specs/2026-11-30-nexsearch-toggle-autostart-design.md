# Design: NexSearch-Schalter und Autostart-Hinweis

Status: **Teil 1 und Teil 2 am 2026-11-30 vom Nutzer freigegeben.** Teil 1 nutzt Weg A, Teil 2 den Hinweis mit Button. Basis: `97b0cd0` (0.2.2). Die Aussagen zum Code stammen aus Code-Review, die Änderungen sind noch nicht gebaut oder getestet. Der App-Test ist abgeschlossen und hat am Entwurf nichts geändert.

## Anlass und Ziele

- NexSearch soll sich in den Einstellungen ein- und ausschalten lassen. Den genauen Grund hat der Nutzer nicht genannt.
- NexPanel startet nach einem PC-Neustart nicht mehr. Aktuell fehlen `nexpanel.exe` und der Run-Eintrag; beide stehen in der Defender-Meldung vom 2026-11-29. Dieses Design behebt weder die fehlende EXE noch die Erkennung. Es behebt nur ein zweites Problem: Nach einer Neuinstallation kann der gespeicherte Autostart-Wunsch unbemerkt verloren gehen.

## Nicht Teil dieses Designs

- Defender-Vorfall, Signierung, Veröffentlichung von 0.2.2 und Autostart-Option im Installer
- Schwächen des Updaters und der winit-Absturz
- Entladen von Suchfenster, Such-Thread oder App-Index

**Darf nicht passieren:** NexPanel legt einen fehlenden Autostart-Eintrag ohne Klick des Nutzers wieder an oder umgeht Sicherheitssoftware.

## Teil 1: NexSearch-Schalter

### Ansätze

| Weg | Vorteil | Nachteil |
|---|---|---|
| **A: Kürzel freigeben, Suche sperren (gewählt)** | kleinste Änderung, geringstes Risiko | Suchfenster, Such-Thread und App-Index bleiben geladen |
| B: Suche beim Ausschalten entladen | soll Ressourcen sofort freigeben | höchstes Risiko; sauberes Entladen ist ungeprüft |
| C: Suche erst bei Bedarf laden | lädt beim Start mit „Aus“ nichts davon | mehr Umbau; schaltet man sie später aus, bleibt Geladenes bis zum nächsten Start |

Der Nutzer hat A gewählt. Eine Begründung hat er nicht genannt. A spart keinen RAM.

### Oberfläche

```
[x] NexSearch aktivieren
NEXSEARCH-HOTKEY       [Alt+Leertaste]   (gesperrt, wenn aus)
SUCHFENSTER-POSITION   [Mitte]           (gesperrt, wenn aus)
```

Wie die anderen Schalter ist auch dieser erst bedienbar, wenn die Einstellungen geladen sind.

### Verhalten

- **Aus:** gilt sofort. Das Kürzel wird freigegeben, auch wenn nach einem Konflikt noch das vorherige Kürzel aktiv ist (Fallback). Ein offenes Suchfenster wird geschlossen, laufende Anfragen werden verworfen, Status und Warnung zum Kürzel ausgeblendet. Ein bereits eingereihter Tastendruck öffnet die Suche nicht mehr.
- **Start mit „Aus“:** Das Kürzel wird zu keinem Zeitpunkt registriert. Auch ein Fehler beim Anlegen des Hotkey-Fensters zeigt dann keine Warnung an; ins Log kommt er trotzdem.
- **Ein:** registriert das gespeicherte Kürzel sofort. Ist es belegt, bleibt der Schalter an, und der Hinweis steht nur in den Einstellungen. Die Suche ist dann erst mit einem freien Kürzel erreichbar. Konflikte beim Start und beim Wechsel des Kürzels melden sich wie bisher auch im Tray. Jedes Einschalten versucht die Registrierung erneut.
- **Kürzel und Position** bleiben gespeichert, wenn NexSearch aus ist.
- **Speichern schlägt fehl:** Schalter und Kürzel folgen wie andere Einstellungen dem Stand, den der Einstellungs-Worker zurückmeldet. Wird das Kürzel dabei wieder registriert und ist belegt, erscheint keine Tray-Meldung.
- **Zurücksetzen** schaltet NexSearch ein.
- **Alte Einstellungen oder ungültiger Wert:** NexSearch ist an, andere gültige Einstellungen bleiben erhalten. Ist die ganze Datei unlesbar, gelten wie bisher die Standardwerte, also ebenfalls an.

### Umsetzung

- `config.rs`: neues Feld `search_enabled`, Standard `true`. Es wird tolerant gelesen; jeder Wert außer `true` und `false` wird zu `true`.
- `main.slint`, `config_from` und `apply_config`: Das Feld wird in beide Richtungen übertragen, damit es beim Speichern anderer Einstellungen erhalten bleibt.
- `main.rs`: `sync_hotkey` berücksichtigt Schalter und Kürzel gemeinsam. Eine kleine, testbare Funktion entscheidet, ob registriert, gewechselt, freigegeben oder nichts getan wird und ob eine Tray-Meldung erlaubt ist. Das Speichern anderer Einstellungen löst wie bisher keinen neuen Versuch aus. Der Hotkey-Handler prüft den Schalter, bevor er die Suche öffnet.
- `search_controller.rs`: eine öffentliche Methode zum Schließen, die das vorhandene `hide` nutzt.
- `hotkey.rs`: `HotkeyManager::unregister` und `set_hotkey` sollten unverändert reichen.

### Tests

- **Automatisch, Einstellungen:** fehlendes Feld, `true`/`false`, ungültige Werte, Speichern und Laden, Zurücksetzen.
- **Automatisch, Kürzel:** Start ein/aus, ein→aus→ein, unveränderter Zustand, Kürzelwechsel im ausgeschalteten Zustand, Konflikt→aus→ein, Freigabe des Fallback-Kürzels und die Regeln für Tray-Meldungen.
- **Von Hand (in `docs/testing.md` ergänzen):** Start mit „Aus“, Umschalten im Betrieb, bei „Aus“ ist das Kürzel für ein anderes Programm frei, Einschalten mit belegtem Kürzel, fehlgeschlagenes Speichern, Zurücksetzen und alte Einstellungsdatei. Dazu das Schließen der offenen Suche beim Ausschalten: Sie schließt sich normalerweise schon, wenn sie den Fokus verliert. Lässt sich der Fall von Hand nicht auslösen, wird er als nicht getestet vermerkt.

## Teil 2: Autostart-Hinweis

### Heute

Beim Laden ersetzt `settings_worker.rs` den gespeicherten Wert durch den tatsächlichen Windows-Zustand (`read_autostart`). Fehlt der Eintrag, zeigt er auf eine andere EXE oder ist er im Task-Manager deaktiviert, gilt Autostart als aus. Das nächste Speichern, egal welcher Einstellung, schreibt dann `autostart: false` in die Datei. Der Nutzer erfährt davon nichts.

### Ansätze

| Weg | Vorteil | Nachteil |
|---|---|---|
| Unverändert lassen | kein Aufwand | der gespeicherte Wunsch geht weiter unbemerkt verloren |
| **Hinweis mit Button (gewählt)** | der Nutzer sieht das Problem und entscheidet selbst | Wunsch und Windows-Zustand müssen getrennt geführt werden |
| Eintrag automatisch reparieren | kein Klick nötig | könnte eine Entscheidung von Nutzer oder Sicherheitssoftware rückgängig machen; ausgeschlossen |

### Verhalten

Checkbox und Tray-Haken zeigen weiter den Windows-Zustand, der beim Start oder nach einer Änderung in NexPanel bekannt ist. Änderungen von außen werden wie bisher erst beim nächsten Start erkannt. Ist Autostart gewünscht, aber in Windows nicht aktiv, steht unter der Checkbox ein Hinweis:

| Zustand beim Laden | Hinweis | Aktionen |
|---|---|---|
| Eintrag fehlt oder ist leer | „Autostart war aktiviert, aber der Windows-Eintrag fehlt.“ | „Wieder aktivieren“, „Nicht mehr anzeigen“ |
| Eintrag hat einen anderen Befehl | „Der Autostart-Eintrag gehört nicht zu dieser NexPanel-Version oder wurde geändert. ‚Wieder aktivieren‘ ersetzt ihn.“ | „Wieder aktivieren“, „Nicht mehr anzeigen“ |
| Im Task-Manager deaktiviert | „Autostart ist im Task-Manager deaktiviert. Dort kannst du ihn wieder aktivieren.“ | „Nicht mehr anzeigen“ |
| Registry nicht lesbar | Fehlermeldung wie bisher | keine |

- Beim Laden ändert NexPanel nichts an der Registry. Die Abweichung wird einmal pro Start ins Log geschrieben.
- Wer andere Einstellungen speichert, ändert weder den gespeicherten Wunsch noch die Registry. Auch Zurücksetzen lässt beides unverändert.
- „Wieder aktivieren“ verhält sich wie das Einschalten über die Checkbox und blendet den Hinweis erst nach Erfolg aus. Scheitert es, bleibt der Wunsch gespeichert, und der Fehler wird angezeigt. Wie bisher wird der Eintrag zurückgesetzt, wenn die Datei nicht gespeichert werden kann.
- „Nicht mehr anzeigen“ speichert den Wunsch als aus. Die Registry bleibt unverändert. Scheitert das Speichern, bleibt der Hinweis.
- Auch Umschalten über Checkbox, Tray oder NexSearch gilt als Entscheidung des Nutzers. Einschalten über einen dieser Wege hebt wie bisher auch eine Sperre im Task-Manager auf.
- Ist die Einstellungsdatei unlesbar oder steht dort schon `autostart: false`, gibt es keinen Hinweis. Ein bereits überschriebener Wunsch lässt sich nicht wiederherstellen.

### Umsetzung

- `platform.rs`: Beim Lesen werden die Zustände aktiv, fehlt, anderer Befehl und im Task-Manager deaktiviert unterschieden; Lesefehler werden weiter gemeldet. Die Auswertung kommt in eine reine Funktion, die ohne Registry testbar ist.
- `settings_worker.rs`: Der Worker führt den gespeicherten Wunsch und den Windows-Zustand getrennt. Das Feld `autostart` in `settings.json` enthält den Wunsch, es kommt kein neues Feld dazu. Die UI bekommt weiter den Windows-Zustand und zusätzlich den Hinweis. Für „Nicht mehr anzeigen“ gibt es einen eigenen Befehl. Registry-Zugriffe liegen hinter einer austauschbaren Schnittstelle, damit Tests nie die echte Registry ändern.
- `main.rs` und `main.slint`: Hinweis und Aktionen kommen unter die Autostart-Checkbox.

### Tests

- **Automatisch, ohne echte Registry:** alle Zustände und Lesefehler; andere Einstellungen speichern, Zurücksetzen, „Wieder aktivieren“, „Nicht mehr anzeigen“ und manuelles Umschalten; dazu Fehler beim Schreiben der Registry, beim Speichern der Datei und beim Zurücksetzen des Eintrags.
- **Von Hand, erst nach Klärung des Defender-Vorfalls und mit Zustimmung des Nutzers:** fehlender Eintrag, anderer Befehl, Deaktivierung im Task-Manager und ein Neustart des PCs. `docs/testing.md` (M9) wird angepasst.

## Vorgaben für den Plan

- Teil 1 und Teil 2 werden getrennt umgesetzt und committet, da beide dieselben Dateien ändern, nacheinander.
- Automatische Tests ändern weder echte Einstellungen noch die echte Registry. Solange der Defender-Vorfall offen ist, werden App und Setup auf dem PC des Nutzers nicht gestartet. Tests von Hand gelten bis dahin als nicht ausgeführt.
- Keine neuen Abhängigkeiten. Neue UI-Texte sind wie bisher deutsch.

Offen für die Umsetzung bleiben Namen von Typen und Funktionen, die genaue Anordnung der Aktionen und kleine Textkürzungen. Das beschriebene Verhalten ist verbindlich.
