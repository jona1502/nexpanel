# NexPanel 0.1 – Windows 11 x64

Dieses lokal gebaute Paket enthält nexpanel.exe und PowerShell-Skripte. Es ist nicht codesigniert. Eine Projektlizenz wurde noch nicht gewählt; vor Weitergabe die Projekt- und Abhängigkeitslizenzen klären.

## Installation

ZIP vollständig in einen eigenen Ordner entpacken. PowerShell dort öffnen:

```powershell
./install.ps1
```

Standardziel: %LOCALAPPDATA%\NexPanel\bin. Keine Administratorrechte nötig. Startmenü-Verknüpfung wird angelegt. Die Anwendung startet nicht automatisch; Autostart bleibt unverändert. Falls PowerShell die Skriptausführung beschränkt, zuerst Skript und Herkunft prüfen und die lokale Richtlinie beachten.

Eigenes Ziel ohne Startmenü-Verknüpfung:

```powershell
./install.ps1 -InstallDirectory 'C:\MeinOrdner\NexPanel' -NoShortcut
```

NexPanel danach per Startmenü oder nexpanel.exe öffnen. Tray-Klick schaltet das Panel um; Esc und Schließen blenden aus. Beenden erfolgt im Tray-Menü. --background startet versteckt; --help zeigt Diagnose- und Aufnahmeoptionen.

## Updates

Einstellungen → Updates fragt bei GitHub nach neuen Versionen (Standard: beim Start, höchstens einmal in 24 Stunden; abschaltbar mit „Automatisch prüfen“). Installiert wird nur nach Klick auf „Jetzt aktualisieren“ und nur bei einer Installation mit dem Setup (nexpanel-…-setup.exe): NexPanel lädt das Setup, startet es still und beendet sich; das Setup startet NexPanel danach im Tray neu. Eine Installation mit install.ps1 zeigt neue Versionen nur an; dann das Setup aus dem Release herunterladen und ausführen. Die Releases sind nicht signiert: Die SHA256-Prüfsumme stammt aus demselben Release und belegt nur einen vollständigen Download, nicht die Herkunft.

## Deinstallation

NexPanel im Tray beenden. Das installierte uninstall.ps1 im Installationsordner ausführen (bei Installation mit -NoShortcut ebenfalls -NoShortcut übergeben). Entfernt nur bekannte Paketdateien, die eigene passende Verknüpfung und einen exakt auf diese Installation zeigenden NexPanel-Autostarteintrag. Keine Prozesse werden erzwungen beendet. %LOCALAPPDATA%\NexPanel\settings.json und fremde Dateien bleiben erhalten.

## Grenzen

Helligkeit benötigt DDC/CI oder interne WMI-Unterstützung; nicht jedes Display oder jeder Adapter unterstützt das. Keine Software-Abdunkelung. Timer laufen im Tray weiter, werden bei App-Neustart zurückgesetzt und folgen der Systemzeit. Native Interaktion, Hardware-Schreibzugriffe, Schlaf/Hotplug und andere Rechner benötigen weitere praktische Tests; Performance ist ungemessen.

Quellcode, Voraussetzungen und Teststand: https://github.com/jona1502/nexpanel
