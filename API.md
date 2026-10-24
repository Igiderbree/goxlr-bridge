# goxlr-bridge lokale API (api_version 1)

Gilt für Weboberfläche, Stream-Deck-Plugin und andere lokale Clients. Alle JSON-Felder `snake_case`.

## Verbindung und Sicherheit

- Basis: `http://127.0.0.1:<port>` (Standard **47800**, `api.port` in der Konfiguration). Nur Loopback.
- Jede Anfrage: `Host` muss `127.0.0.1:<port>` oder `localhost:<port>` sein, sonst `403` (Schutz vor DNS-Rebinding).
- `/api/*` wird erlaubt, wenn **eines** zutrifft:
  1. gültiges Token: Header `Authorization: Bearer <token>` oder Query `?token=<token>` (Plugin, Skripte),
  2. `Origin` vorhanden und gleich `http://127.0.0.1:<port>` oder `http://localhost:<port>` (Weboberfläche),
  3. kein `Origin`, aber `Sec-Fetch-Site: same-origin` oder `none` (Weboberfläche, GET).
  Sonst `401`. Fremde `Origin`-Werte (andere Webseiten) werden immer mit `403` abgelehnt, auch mit Token.
- Statische Dateien der Weboberfläche (`/`, `/assets/*`) brauchen kein Token.
- Das Token steht in der Konfiguration (`api.token`), wird beim ersten Start zufällig erzeugt und im
  Bereich „Stream Deck“ der Weboberfläche angezeigt (`GET /api/streamdeck`).
- Fehler: `{"error": "text"}` mit passendem Status; Validierungsfehler `422 {"errors": ["..."]}`.

## Datentypen

### Farbe
`"#RRGGBB"` (Großbuchstaben oder klein).

### Target (aufgelöstes Ziel eines Slots)
```json
{"kind":"cell","channel":"<id>","mix":"<id>"}     // Kanal in einem Mix (Matrix-Zelle)
{"kind":"channel","channel":"<id>"}               // Kanal-Master
{"kind":"mix","mix":"<id>"}                       // Mix-Master
```
`channel`/`mix` sind Wave-Link-IDs (z. B. `PCM_OUT_00_V_12_SD7`, `PCM_IN_01_V_00_SD1`).

### Curve
```json
{"type":"linear"}
{"type":"log","k":2.0}                              // Audio-Taper, k > 0 (Standard 2.0)
{"type":"points","points":[[0,0],[0.5,0.2],[1,1]]}  // x/y in 0..1, x aufsteigend, y nicht fallend, erster x=0, letzter x=1
```
Fader 0..255 → x = wert/255 → Kurve → y → `level = min + y*(max-min)` (Wave-Link-Pegel 0..1).

### Slot
```json
{"name":"Musik","channel":"<id>|null","mix":"<id>|null","color":"#3B82F6|null",
 "curve":{"type":"linear"},"min":0.0,"max":1.0}
```
`name` leer/`null` = Name aus Wave Link.

### Group
```json
{"id":"g1","name":"Personal Mix","kind":"mix","channel":null,"mix":"<id>","alt":"g2|null",
 "color":"#3B82F6|null","slots":[Slot,Slot,Slot,Slot]}
```
- `kind`:
  - `"mix"`: `mix` gesetzt; Slot *i* = `slots[i].channel` in diesem Mix.
  - `"channel"`: `channel` gesetzt; Slot *i* = dieser Kanal im Mix `slots[i].mix`.
  - `"free"`: Slot *i* = `slots[i].channel` × `slots[i].mix` (nur Kanal = Kanal-Master, nur Mix = Mix-Master).
- `alt`: Gruppe, auf die die Action `view.toggle` wechselt (z. B. Spalten- ↔ Zeilenansicht). Genau 4 Slots; leere Slots haben `channel`/`mix` = `null`.

### Action
Flaches Objekt mit `type` und Parametern. Registry (`GET /api/actions`) listet alle.
| type | Parameter | Wirkung |
|---|---|---|
| `noop` | – | nichts |
| `group.select` | `id` | Gruppe aktivieren |
| `group.next` / `group.prev` | – | nächste/vorherige Gruppe (zyklisch) |
| `view.toggle` | – | auf `alt` der aktiven Gruppe wechseln |
| `slot.mute.toggle` | `slot` 0..3 | Mute des Slot-Ziels umschalten |
| `slot.mute.set` | `slot`, `muted` bool | Mute setzen |
| `slot.level.set` | `slot`, `value` 0..1 | Fader-Position (vor Kurve) setzen |
| `slot.level.step` | `slot`, `delta` (-1..1) | Fader-Position relativ ändern |
| `monitoring.mode` | `mode` = `direct` \| `wavelink` \| `toggle` | Monitoring-Modus umschalten (siehe unten) |
| `device.reapply` | – | GoXLR-Konfiguration neu schreiben |
| `config.reload` | – | Konfigurationsdatei neu einlesen |

### Config (`GET/PUT /api/config`)
```json
{
 "schema_version": 1,
 "api": {"port": 47800, "token": "***"},
 "wavelink": {"port": null},
 "timing": {"touch_timeout_ms": 1500, "send_interval_ms": 40, "motor_settle_ms": 700},
 "device": {
   "mic": {"type":"dynamic","gain":50},
   "routing": {"mic":["chat_mic"],"system":["headphones"]},
   "volumes": {"system":255,"mic":255,"headphones":100},
   "faders": ["line_in","console","sample","music"]
 },
 "display": {"brightness": 100, "scribble": "name"},
 "monitoring": {"mic_channel":"Chat Mic (2- TC-HELICON GoXLR)","monitor_mix":"Personal Mix","mode":"wavelink",
                "trim_db":0.0,"curve":{"type":"linear"},"saved_muted":null,"user_mute":false},
 "groups": [Group, ...],
 "active_group": "g1",
 "buttons": {"EffectSelect1": {"type":"group.select","id":"g1"}, "Fader1Mute": {"type":"slot.mute.toggle","slot":0}},
 "encoders": {"Pitch": {"cw": Action, "ccw": Action}}
}
```
- `GET` maskiert `api.token` als `"***"`; `PUT` mit `"***"` behält das bestehende Token.
- Grenzen: `mic.type` dynamic|condenser|jack, `mic.gain` 0..72, `volumes.*` 0..255, `display.brightness` 0..100,
  `display.scribble` name|group|value, `timing.*` positiv. Tastennamen: `Fader1Mute..Fader4Mute`, `MicrophoneMute`,
  `Bleep`, `EffectSelect1..6`, `EffectFx`, `EffectMegaphone`, `EffectRobot`, `EffectHardTune`, `SamplerSelectA..C`,
  `SamplerTopLeft`, `SamplerTopRight`, `SamplerBottomLeft`, `SamplerBottomRight`, `SamplerClear`.
  Encoder: `Pitch`, `Gender`, `Reverb`, `Echo`.
- `PUT` validiert, speichert atomar (temp + rename), legt ein Backup an und wendet live an. Antwort `{"ok":true,"restart_required":bool}`;
  `restart_required` ist `true`, wenn `api.port` oder `wavelink.port` geändert wurde (wirkt erst nach Neustart). Ungültig: `422 {"errors":[..]}`, die Datei bleibt unverändert.
- Standardbelegung (frische Installation): Mute-Tasten unter den Fadern = `slot.mute.toggle` Slot 0..3, Sampler-Bank A/B/C = `group.select` `g1`/`g2`/`g3`; alles andere unbelegt (`noop`).
- Änderungen an `config.json` von Hand werden innerhalb von ca. 2 s erkannt und live übernommen (ungültige Dateien werden ignoriert und im Log gemeldet).

### Monitoring-Modus
Zwei Wege, sich im Kopfhörer zu hören; Wave Link bleibt die Einstellstelle.
- `wavelink`: Mikrofon läuft über Wave Link in den Monitor-Mix (Standard). Das GoXLR-Routing Mic -> Kopfhörer ist aus, Mic Monitor 0.
- `direct`: Das GoXLR routet Mic -> Kopfhörer. Die Bridge stellt das Mikrofon im Monitor-Mix in Wave Link **stumm** (gegen Doppeltes Hören),
  der Regler dieses Kanals in diesem Mix bleibt beweglich und steuert live "Mic Monitor" am GoXLR: `Mic Monitor = 255 * Kurve(Pegel) * 10^(trim_db/20)`.
  Ein Mute, den der Nutzer setzt (Wave-Link-Mute-Taste an diesem Kanal/Mix, Slot-Mute am GoXLR, Stream Deck), wirkt als `user_mute` auf das Direkt-Signal; die Zelle in Wave Link bleibt stumm.
- `mic_channel` / `monitor_mix`: Namen in Wave Link (ohne Beachtung der Groß-/Kleinschreibung); beim ersten Wave-Link-Kontakt vorbelegt (erster Hardware-Kanal mit "mic", Mix mit "Personal").
- `saved_muted` / `user_mute` sind Laufzeitzustand (werden gespeichert); `mode` überlebt Neustart und GoXLR-Reset. Beim sauberen Beenden macht die Bridge Direct rückgängig (Mic im Monitor-Mix wie vorher, GoXLR-Route aus), loggt das und behält `mode`.
- `PUT /api/config` darf `mode` nicht ersetzen wollen: Umschalten nur über die Action `monitoring.mode`.

### Snapshot (`GET /api/state` und WebSocket `state`)
```json
{
 "connections": {"goxlr":"connected","wavelink":"connected","streamdeck_clients":1},
 "goxlr": {"firmware":"1.4.3 (build 110)","serial":"S210806377CQK","mic_level":12},
 "monitoring": {"mode":"direct","resolved":true,"cell_present":true,"user_mute":false,"level":0.5,"volume":128,
                "trim_db":0.0,"mic_channel":"Chat Mic (2- TC-HELICON GoXLR)","monitor_mix":"Personal Mix"},
 "active_group": "g1",
 "slots": [
   {"index":0,"name":"Chat","color":"#3B82F6","target":{"kind":"cell","channel":"..","mix":".."},
    "level":0.82,"fader":210,"muted":false,"touched":false}
 ],
 "buttons_pressed": ["Fader1Mute"],
 "matrix": {
   "channels":[{"id":"..","name":"Music","type":"Software","level":1.0,"muted":false,
                "mixes":[{"id":"..","level":1.0,"muted":false}]}],
   "mixes":[{"id":"..","name":"Personal Mix","level":1.0,"muted":false}]
 }
}
```
`goxlr.mic_level` ist der Mikrofonpegel des Geräts in Prozent (0..100, linear aus dem Rohwert 0..4095); fehlt, bis der erste gültige Wert vorliegt.
`slots` hat immer 4 Einträge (leere: `target:null`, `level:null`, `muted:false`). `connections.*` ist
`connected` | `connecting` | `disconnected`.

## REST

| Methode Pfad | Beschreibung |
|---|---|
| `GET /api/version` | `{"name":"goxlr-bridge","version":"0.1.0","api_version":1,"schema_version":1}` |
| `GET /api/state` | Snapshot |
| `GET /api/matrix` | `matrix` aus dem Snapshot |
| `GET /api/groups` | `[{"id","name","kind","color","alt"}]` (für Dropdowns; `alt` = Id der Alt-Gruppe oder `null`) |
| `GET /api/config` / `PUT /api/config` | siehe oben |
| `GET /api/config/export` | Konfiguration als Download (Token maskiert) |
| `GET /api/actions` | Registry: `[{"type","label","params":[{"name","kind":"slot|group|bool|number|choice","min","max","options"}]}]` (`options` nur bei `choice`) |
| `POST /api/actions` | Body: Action (+ optional `"source":"web|streamdeck|api"`); Antwort `{"ok":true}`; ungültige Action oder Parameter: `422 {"errors":[..]}` |
| `GET /api/backups` | `[{"name":"config-20261024-031500.json","time":"2026-10-24T03:15:00Z","size":1234}]` |
| `POST /api/backups/<name>/restore` | Backup wiederherstellen |
| `POST /api/device/apply` | GoXLR-Konfiguration neu schreiben |
| `GET /api/logs?limit=200` | `[{"time":"..","level":"info|warn|error","msg":".."}]` |
| `GET /api/streamdeck` | `{"token":"..","clients":1,"plugin_available":true,"plugin_url":"/api/streamdeck/plugin"}` |
| `GET /api/streamdeck/plugin` | `.streamDeckPlugin`-Datei |
| `GET /api/system` | `{"version","config_path","autostart":{"enabled":false}}` |
| `POST /api/system/autostart` | Body `{"enabled":bool}` |

## WebSocket `GET /api/ws[?token=..]`

Gleiche Sicherheitsregeln (bei Browsern entscheidet `Origin`). Server → Client (JSON-Text):
```json
{"type":"state","data":Snapshot}                 // sofort nach Verbindung und bei Änderungen (max. ca. 10/s)
{"type":"log","entry":{"time":"..","level":"info","msg":".."}}
{"type":"config_changed"}                        // Konfiguration wurde geändert (neu laden)
{"type":"action_result","id":"<client-id>","ok":true,"error":null}
```
Client → Server:
```json
{"type":"hello","client":"streamdeck"}           // optional; zählt in streamdeck_clients, wenn client == "streamdeck"
{"type":"action","id":"<client-id>","action":{"type":"group.select","id":"g1"},"source":"streamdeck"}
```
Jede `action`-Nachricht wird mit `action_result` und derselben `id` beantwortet (`ok:false` mit `error` bei ungültiger Action). Ping/Pong-Frames werden beantwortet. Bei Verbindungsabbruch verbindet sich der Client mit Backoff neu.
