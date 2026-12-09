# NexPanel für Linux (x86_64, Vorabversion)

Dieses Paket enthält `nexpanel` samt Startmenü-Eintrag, Icons und Installationsskripten. Es ist nicht signiert, und eine Projektlizenz wurde noch nicht gewählt; vor Weitergabe die Projekt- und Abhängigkeitslizenzen klären (`THIRD-PARTY-NOTICES.md`).

## Voraussetzungen

- Ubuntu 24.04 (GNOME) oder KDE Plasma 6; andere aktuelle Distributionen sollten gehen, sind aber nicht getestet. Das Binary wird auf Ubuntu 22.04 gebaut und braucht glibc 2.35 oder neuer.
- X11 oder eine Wayland-Sitzung mit XWayland. NexPanel nutzt in v1 immer X11 (unter Wayland über XWayland); natives Wayland, der globale NexSearch-Hotkey unter reinem Wayland und die genaue Popup-Position dort sind nicht umgesetzt.
- Tray: StatusNotifierItem. KDE bringt das mit. Unter GNOME muss die Erweiterung „AppIndicator and KStatusNotifierItem Support“ aktiv sein (Ubuntu liefert sie mit, Paket `gnome-shell-extension-appindicator`). Ohne Tray öffnet sich das Panel beim Start und ist über den NexSearch-Hotkey sowie einen zweiten Programmstart erreichbar.
- Laufzeitbibliotheken: fontconfig, xkbcommon, X11 (alle auf Desktop-Installationen vorhanden). Für Audio PulseAudio oder PipeWire mit `pipewire-pulse` (`libpulse0`).

## Installation (nur für den eigenen Benutzer, kein sudo)

```sh
tar -xzf nexpanel-<Version>-linux-x86_64.tar.gz
cd nexpanel-<Version>-linux-x86_64
./install.sh
```

Das Skript kopiert nach `~/.local/bin/nexpanel`, `~/.local/share/applications/nexpanel.desktop`, `~/.local/share/icons/hicolor/...` und `~/.local/share/doc/nexpanel/`. Ein anderes Ziel: `./install.sh --prefix /absoluter/pfad`. Danach „NexPanel“ im Anwendungsmenü starten oder `~/.local/bin/nexpanel` ausführen (`--background` startet ohne Fenster im Tray). Autostart wird nur in den Einstellungen von NexPanel aktiviert („Bei der Anmeldung starten“), nie durch die Installation.

Die SHA256-Prüfsumme (`.sha256` neben dem Archiv, `sha256sum -c nexpanel-<Version>-linux-x86_64.tar.gz.sha256`) belegt nur einen vollständigen Download, nicht die Herkunft.

## Debian/Ubuntu-Paket

Alternativ `nexpanel_<Version>-1_amd64.deb` installieren (`sudo apt install ./nexpanel_<Version>-1_amd64.deb`); es legt `/usr/bin/nexpanel`, den Menüeintrag und die Icons systemweit an. Entfernen mit `sudo apt remove nexpanel`.

## Deinstallation

NexPanel im Tray-Menü beenden, dann im Paketordner `./uninstall.sh` (bei `--prefix` mit demselben Wert). Entfernt nur die Dateien dieses Pakets und einen Autostart-Eintrag, der genau auf diese Installation zeigt. Einstellungen (`~/.config/nexpanel/settings.json`) und fremde Dateien bleiben.

## Updates

Es gibt unter Linux keinen eingebauten Updater: neue Version herunterladen und `install.sh` erneut ausführen (ersetzt die alte Version; vorher NexPanel beenden) beziehungsweise das neue `.deb` installieren.

## Grenzen (v1)

Keine GPU-/VRAM-Anzeige, kein Wayland-Hotkey. Audio folgt dem Standardgerät (keine Geräteliste, kein Gerätewechsel in NexPanel). Helligkeit nur für das eingebaute Laptop-Display (Backlight, per logind); keine DDC/CI-Helligkeit externer Monitore, kein Display-Hotplug. Weitere Einschränkungen und der Teststand stehen im Repository: https://github.com/jona1502/nexpanel
