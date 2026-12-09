# goxlr-bridge

Der GoXLR (Full, motorisierte Fader) als Hardware-Controller für Elgato Wave Link 3, ohne die TC-Helicon-App.
Audio (Mikro rein, Kopfhörer raus) läuft über den TC-Helicon-**Treiber**, die Steuerung (Fader, Tasten, LEDs, Scribbles, Mic-Gain, Routing)
über dessen API-DLL. Wave Link ist die einzige Stelle, an der Audio eingestellt wird.

> Privates Hobbyprojekt, nicht verbunden mit TC-Helicon, Music Tribe oder Elgato/Corsair. GoXLR und Wave Link sind Marken ihrer Inhaber.
> Nur Windows. Benutzung auf eigene Gefahr.

## Voraussetzungen

- Windows 10/11, GoXLR (Full) mit dem offiziellen **TC-Helicon-Treiber**. Kein WinUSB/Zadig, keine weiteren Treiber.
- Elgato **Wave Link 3**.
- Die TC-Helicon-App (GoXLR App) und das GoXLR Utility dürfen nicht gleichzeitig laufen (`run` prüft das).
  Das Audio-Panel des Treibers (`GoXLRAudioCplApp.exe`) stört nicht.

## Installieren

`GoXLR-Bridge-Setup-<version>.exe` von der Release-Seite herunterladen und ausführen. Installiert wird nur für den angemeldeten Benutzer
(keine Admin-Rechte) nach `%LOCALAPPDATA%\Programs\GoXLR Bridge`; optional mit Autostart. Ein Update installiert einfach über die
alte Fassung, eine laufende Bridge wird dafür sauber beendet. Konfiguration, Backups und Logs liegen neben der exe und bleiben bei Update
und Deinstallation erhalten.

Hinweis: Setup und exe sind nicht signiert. Windows SmartScreen fragt deshalb nach, und mit aktivem **Smart App Control** kann Windows
sie blockieren. Dann aus dem Quellcode bauen (unten).

## Bauen und starten

```powershell
# Weboberfläche (einmalig bzw. nach Änderungen; Node.js nötig). Ein fertiger Stand liegt in web\dist bei.
cd web ; npm install ; npm run build ; cd ..
# Programm (bettet web\dist in die exe ein; Rust stable nötig)
cargo build --release
# starten (Tray-Icon unten rechts; Linksklick öffnet die Weboberfläche)
.\target\release\goxlr-bridge.exe run
```

Weboberfläche: <http://127.0.0.1:47800/>. Beenden: Tray-Icon, rechter Klick, "Beenden".

Installer selbst bauen (braucht [Inno Setup 6](https://jrsoftware.org/isinfo.php)):

```powershell
powershell -File installer\build.ps1
```

Das Setup landet in `installer\Output\`. Ein Git-Tag `v*` baut es auf GitHub automatisch und hängt es an ein Release
(`.github/workflows/release.yml`).

## Befehle

| Befehl | Zweck |
|---|---|
| `goxlr-bridge run` | Hauptprozess: Gerät besitzen, Konfiguration schreiben, Wave Link koppeln, API/Web/Tray |
| `goxlr-bridge monitor` / `level [s]` / `probe` / `status` | lesende Werkzeuge; fragen einen laufenden `run` über die Pipe, sonst direkt |
| `goxlr-bridge apply [--dry-run]` | Gerätekonfiguration einmal schreiben (nur ohne `run`) |
| `goxlr-bridge move <kanal-id> <0-255>` / `assign <fader> <kanal-id>` | Gerätetests (nur ohne `run`) |
| `goxlr-bridge wavelink dump\|raw\|events <s>\|subscribe <s>\|test-write\|set-level` | Wave-Link-Werkzeuge (Entwicklung) |
| `goxlr-bridge list` | Geräte des Treibers |
| `goxlr-bridge led-probe <fader 1-4>` | LED-Hardware-Probe an einem Fader (bei laufendem `run`) |
| `goxlr-bridge levelsim-check` / `levelsim-test [meter\|gradient_meter] [--max A]` / `levelsim-rate [Kanal Gerät]` | Pegelsimulation: Sicherheitsbericht, Machbarkeitstest (bei laufendem `run`), Meter-Ratenmessung |

## Konfiguration

`config.json` neben der exe bzw. im Elternordner (so findet `target\release\goxlr-bridge.exe` die Datei im Projektordner), nie im
Arbeitsverzeichnis. Fehlt sie, wird sie beim ersten Start angelegt, mit einem zufälligen API-Token. Bearbeiten über die Weboberfläche oder
von Hand (wird nach ca. 2 s live übernommen; ungültige Dateien werden ignoriert). Speichern ist atomar, es gibt Backups (`backups\`, die
letzten 20). Format: siehe `API.md`. `config.json`, `backups\` und `logs\` stehen in `.gitignore` und gehören nicht ins Repository.

Logs: `logs\goxlr-bridge.log` (rollierend) und die Seite "System". Entwicklungsbefehle: `bench`, `effects-test`, `poke-open`, `poke-reset` (mit `--no-lock` neben einem laufenden `run`).

## Dokumente

- `STATUS.md` aktueller Stand, `ROADMAP.md` spätere Features
- `API.md` lokale API (REST + WebSocket), `DESIGN.md` Designregeln der Oberfläche
- `ARCHITEKTUR.md` Technik und Gesamtarchitektur, `DIAGNOSE.md` Treiber-/USB-Diagnose
- `DECISIONS.md` getroffene Entscheidungen, `MORGEN.md` Teststand und Testliste

## Tests

`cargo test`. `web\`: `npm test`. `streamdeck\`: `npm test`. Auf GitHub laufen alle drei bei jedem Push (`.github/workflows/ci.yml`).
Zusätzlich: `powershell -File tools\snapshot.ps1 <name>` legt `.snapshots\<name>.zip` an.

## Lizenz

MIT, siehe `LICENSE`. Protokollwissen (Command-IDs, Formate) stammt aus dem MIT-lizenzierten
[goxlr-utility](https://github.com/GoXLR-on-Linux/goxlr-utility) (© 2022-2024 Craig McLure, Nathan Adams); es ist nur als Referenz genutzt,
nicht als Laufzeitabhängigkeit. Die Formate sind an den Stellen in den Quelldateien genannt. Details: `THIRD_PARTY.md`.
