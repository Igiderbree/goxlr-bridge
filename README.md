# goxlr-bridge

Der GoXLR (Full, motorisierte Fader) als Hardware-Controller für Elgato Wave Link 3, ohne die TC-Helicon-App.
Audio (Mikro rein, Kopfhörer raus) läuft über den TC-Helicon-**Treiber**, die Steuerung (Fader, Tasten, LEDs, Scribbles, Mic-Gain, Routing)
über dessen API-DLL. Wave Link ist die einzige Stelle, an der Audio eingestellt wird.

## Bauen und starten

```powershell
# Weboberfläche (einmalig bzw. nach Änderungen; Node.js nötig)
cd <Projektordner>\web ; npm install ; npm run build
# Programm (bettet web\dist in die exe ein)
cd <Projektordner> ; cargo build --release
# starten (Tray-Icon unten rechts; Linksklick öffnet die Weboberfläche)
<Projektordner>\target\release\goxlr-bridge.exe run
```

Weboberfläche: <http://127.0.0.1:47800/>. Beenden: Tray-Icon, rechter Klick, "Beenden".

Das GoXLR-Utility und die TC-Helicon-App dürfen nicht gleichzeitig laufen (`run` prüft das). Das Audio-Panel des Treibers (`GoXLRAudioCplApp.exe`) stört nicht.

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

`config.json` im Projektordner (neben der exe bzw. im Elternordner, nie im Arbeitsverzeichnis), `schema_version` 1. Bearbeiten über die
Weboberfläche oder von Hand (wird nach ca. 2 s live übernommen; ungültige Dateien werden ignoriert). Speichern ist atomar, es gibt Backups
(`backups\`, die letzten 20). Format: siehe `API.md`.

Logs: `logs\goxlr-bridge.log` (rollierend) und die Seite "System". Entwicklungsbefehle: `bench`, `effects-test`, `poke-open`, `poke-reset` (mit `--no-lock` neben einem laufenden `run`).

## Dokumente

- `API.md` lokale API (REST + WebSocket), `DESIGN.md` Designregeln der Oberfläche
- `ARCHITEKTUR.md` Technik und Gesamtarchitektur, `DIAGNOSE.md` Treiber-/USB-Diagnose
- `DECISIONS.md` getroffene Entscheidungen, `ROADMAP.md` spätere Features, `MORGEN.md` Teststand und Testliste

## Tests

`cargo test` (50 Unit-Tests: Kurven, Mapping, Echo-Unterdrückung, Config, API-Sicherheit, LED-Format). `web\`: `npm test`. `streamdeck\`: `npm test`.
Das Projekt liegt in Git (siehe DECISIONS.md D21). Zusätzlich: `powershell -File tools\snapshot.ps1 <name>` legt `.snapshots\<name>.zip` an.

## Lizenzhinweis

Protokollwissen (Command-IDs, Formate) stammt aus dem MIT-lizenzierten goxlr-utility (© 2022-2024 Craig McLure, Nathan Adams); es ist nur als
Referenz genutzt, nicht als Laufzeitabhängigkeit. Die Formate sind an den Stellen in den Quelldateien genannt.
