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
 "curve":{"type":"linear"},"min":0.0,"max":1.0,"fader_led":null}
```
`name` leer/`null` = Name aus Wave Link.

### Group
```json
{"id":"g1","name":"Personal Mix","kind":"mix","channel":null,"mix":"<id>","alt":"g2|null",
 "color":"#3B82F6|null","fader_led":null,"slots":[Slot,Slot,Slot,Slot]}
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
 "schema_version": 2,
 "api": {"port": 47800, "token": "***"},
 "wavelink": {"port": null},
 "timing": {"touch_timeout_ms": 1500, "send_interval_ms": 40, "motor_settle_ms": 700},
 "device": {
   "mic": {"type":"dynamic","gain":50},
   "volumes": {"system":255,"mic":255,"headphones":100},
   "faders": ["game","chat","music","sample"],
   "io": {"line_in": {"enabled":false,"volume":192,"monitor":false},
          "console": {"enabled":false,"volume":192,"monitor":false},
          "line_out":{"mode":"off","volume":0,"mic_monitor":false}}
 },
 "display": {"brightness": 100, "scribble": "name", "fader_led": FaderLed, "fader_led_swap": false, "level_sim": false},
 "led_templates": [],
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

### Fader-LEDs (LED-Leiste neben den Fadern)
Hardware (aus dem goxlr-utility): pro Fader **zwei Farben** (`colour_one` = unten, `colour_two` = oben; am Gerät geprüft, Firmware 1.4.3: der erste Farbplatz des Faders ist oben, die Bridge schreibt entsprechend; `display.fader_led_swap` nur für Sonderfälle) und ein **Anzeigestil**.
Die Leiste zeigt immer die Faderposition (die Hardware leuchtet bis zur Position, auch bei Motorfahrt). Mehrstufige Verläufe, einzelne LEDs oder ein frei setzbarer Meter-Balken sind in der Hardware **nicht** vorgesehen.

```json
{"style":"gradient","mode":"static","source":"position",
 "stops":[{"pos":0.0,"color":"#00FF00"},{"pos":1.0,"color":"#FF0000"}]}
```
- `style`: `two_colour` (Hardware-Bytes gradient=0, meter=0), `gradient` (1/0), `meter` (0/1: die Hardware zeigt dabei den Pegel des Fader-Kanals im GoXLR selbst, nicht den aus Wave Link), `gradient_meter` (1/1).
- `mode`:
  - `static`: Farbe 1 = erster Stützpunkt, Farbe 2 = letzter Stützpunkt, die Hardware rechnet den Verlauf unten -> oben (feste Farben). Mehr als 2 Stützpunkte: nur erster und letzter wirken; für mehrere Stützpunkte `relative` verwenden.
  - `relative`: Die Bridge berechnet aus einem Wert (0..1) die Farbe über **alle** Stützpunkte (linear) und schreibt sie bei Änderung (Farbe 1 = Farbe 2 = berechnete Farbe; auf 16 Stufen gerundet, höchstens ca. 8 Schreibvorgänge pro Sekunde).
- `source` (nur `relative`): `position` = Faderposition 0..1, `level` = echter Wave-Link-Pegel des Slot-Ziels (Peak aus `levelMeterChanged`, 0..1). Die Balkenlänge bleibt die Faderposition, der Pegel wirkt als **Farbe**.
- Farbformel `relative` (Bridge und Vorschau müssen gleich rechnen): Wert `v` (0..1) wird auf Sechzehntel gerundet (`round(v*16)/16`), dann lineare Interpolation je RGB-Kanal zwischen den benachbarten Stützpunkten (vor dem ersten bzw. nach dem letzten Stützpunkt: dessen Farbe).
- `stops`: leer = einfarbig in Slot-/Gruppenfarbe (bzw. Standardgrün). Sonst 2 bis 8 Stützpunkte, `pos` streng aufsteigend in 0..1, `color` `#RRGGBB`.
- Auflösung je Slot: `slot.fader_led` vor `group.fader_led` vor `display.fader_led`.
- Konfiguration: `groups[].fader_led`, `groups[].slots[].fader_led` (jeweils `null` = erben), `display.fader_led` (Standard), `display.fader_led_swap` (bool: Farbe 1/2 vertauschen, falls die Hardware sie andersherum zeigt), `led_templates`: `[{"id":"t1","name":"Mein Verlauf","led":FaderLed}]` (eigene Vorlagen; fertige Vorlagen liefert die Oberfläche selbst).
- Snapshot je Slot: `"led": {"style":"gradient","colour_one":"#00FF00","colour_two":"#FF0000"}` = was gerade an das Gerät geschrieben ist (für die Live-Darstellung: Balken bis `fader`/255, Farben je nach Stil).
- `POST /api/led/test` Body `{"slot":0,"led":FaderLed,"sweep":true}`: zeigt die Darstellung 12 s lang am Gerät (überschreibt die Konfiguration des Slots nur vorübergehend); mit `sweep` fährt der Motorfader dabei 0 -> 100 % -> 0 und danach auf seine Position zurück. `DELETE /api/led/test` beendet den Test sofort. Antwort `{"ok":true}`; `422` bei ungültigem `led`.
### Feste Belegung (`device.io`, Schema 2)
Das GoXLR-Routing wird nicht mehr frei eingestellt, sondern folgt aus `device.io` (siehe `belegung.rs`):

| Gerät am PC / Buchse | Kanal | Richtung | Verwendung |
|---|---|---|---|
| System (GoXLR) | `system` | PC → GoXLR | Wave-Link-Monitor → Kopfhörer (+ Line Out, wenn Kopie) |
| Game/Chat/Music/Sample (GoXLR) | `game` … `sample` | PC → GoXLR | Fader 1-4, nur Ersatzsignal der Pegelanzeige, nirgendwohin geroutet |
| Chat Mic (GoXLR) | `mic` | GoXLR → PC | Mikrofon (`mic → chat_mic`; `→ headphones` steuert der Monitoring-Modus) |
| Broadcast Stream Mix (GoXLR) | `line_in` | GoXLR → PC | Line In (`line_in → broadcast`), optional direkt abgehört |
| Sampler (GoXLR) | `console` | GoXLR → PC | Console optisch (`console → sampler`), optional direkt abgehört |
| Line Out (Buchse) | `line_out` | GoXLR → Gerät | aus oder Kopie des Kopfhörers, eigener Pegel |

- `io.line_in` / `io.console`: `enabled`, `volume` (0..255, wirksam nur wenn an), `monitor` (zusätzlich auf den Kopfhörer und, bei Line-Out-Kopie, auf Line Out).
- `io.line_out`: `mode` `off` | `headphones`, `volume` (0..255, Start 0), `mic_monitor` (Direct Monitoring des Mikrofons auch auf Line Out, nur im Modus Direct).
- Validierung (422 bzw. beim Laden der Datei ignoriert mit Log): `device.faders` muss `game, chat, music, sample` sein; `device.routing` muss leer sein oder genau der Belegung entsprechen (Meldung nennt Erwartet/Gefunden); `device.volumes` darf `line_in`, `console`, `line_out` nicht enthalten; nichts vom PC (`system`, `game`, `chat`, `music`, `sample`) auf `chat_mic`, `broadcast`, `sampler` (Rückkopplung).
- Migration 1 → 2: das alte freie Routing wird in `io` übernommen (Line In/Console an, wenn sie irgendwohin geroutet waren; Line Out = Kopie, wenn `system → line_out`), `routing` entfällt, Fader werden fest gesetzt.
- `GET /api/belegung` (lesen, auch Netz-Nur-Ansicht): `{rows: [{device, channel, direction, usage, active}], routing: {Eingang: [Ausgänge]}}` — gespeicherter Stand inklusive dessen, was der Monitoring-Modus gerade setzt.

### Pegelanzeige über Ersatzsignal (`display.level_sim`)
- `display.level_sim` (bool, Standard `false`): Fader 1-4 liegen fest auf den GoXLR-Kanälen Game, Chat, Music, Sample, die nirgendwohin geroutet sind; je Fader spielt die Bridge einen leisen 60-Hz-Ton, dessen Amplitude dem Wave-Link-Pegel des Slot-Ziels folgt. Nur Slots mit Pegel-Stil (`meter`, empfohlen `gradient_meter`) bekommen einen Ton. Die feste Belegung routet diese vier Kanäle nie; ein abweichendes `device.routing` wird ohnehin abgelehnt.
- Ausschlag je LED-Einstellung (global `display.fader_led`, überschreibbar je Gruppe/Slot): `FaderLed.meter` = `{"gain_db":0,"floor_db":-60,"release_ms":0,"hold_ms":0}`; `gain_db` -20..20 (Empfindlichkeit), `floor_db` -72..-12 (untere Grenze des Anzeigebereichs, darunter dunkel), `release_ms` 0..5000 (Abfall über die ganze Leiste, Anstieg immer sofort), `hold_ms` 0..5000 (Spitzenhaltung). Füllung = clamp((60·m − 60 + gain − floor) / −floor); die Amplitude des Ersatzsignals ist nie größer als bei voller Leiste (-14 dBFS), die harte Grenze von -12 dBFS bleibt.
- Snapshot: `slots[].sim_fill` (Füllung 0..1, die der Ton gerade darstellt, `null` = kein Ton), `slots[].meter` (0..1 = -60..0 dBFS, `null` wenn nicht abonniert) und `levelsim` = `{enabled, playing, problems[]}`; `problems` nennt die verletzte Sicherheitsregel (dann ist der Ton aus).
- Vorlagen der Oberfläche: „Aussteuerung (unten Grün, oben Rot)“ und „Aussteuerung einfarbig“, beide `gradient_meter`, statisch.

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
    "level":0.82,"fader":210,"muted":false,"touched":false,
    "led":{"style":"gradient","colour_one":"#00FF00","colour_two":"#FF0000"},"meter":0.62}
 ],
 "levelsim": {"enabled":true,"playing":true,"problems":[]},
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
| `POST /api/led/test` / `DELETE /api/led/test` | LED-Darstellung am Gerät testen (siehe Fader-LEDs) |
| `GET /api/levelsim` / `POST /api/levelsim/test` | Entwicklung: Status und Start des Machbarkeitstests der Pegelsimulation (Body `{"style":"meter"|"gradient_meter","max_amplitude":0.2}`) |
| `POST /api/led/probe` | Entwicklung: Body `{"fader":0..3}`, schreibt ein Farbmuster in alle 14 Farbplätze eines Faders (3 Stile je 7 s) und stellt danach die Anzeige wieder her |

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


## Netzwerkzugriff (optional, Standard: aus)

Die Weboberfläche kann zusätzlich im Heimnetz erreichbar sein. Lokal (`127.0.0.1:api.port`) ändert sich nichts: kein Login, Token/Same-Origin-Regeln wie oben.

**Listener.** Nur wenn `network.enabled` und ein Administrator-Passwort gesetzt ist, bindet die Bridge je eine Adresse an **private IPv4-Adressen** (10/8, 172.16/12, 192.168/16) aktiver Adapter, Port `network.port` (Standard 47801). Nie `0.0.0.0`. Die Adressen werden alle 5 s neu erkannt. Die Windows-Firewall wird **nicht** verändert; `GET /api/network` liefert die Befehle (`firewall.enable` / `firewall.disable`: Regel nur Profil „Privat“, nur dieser Port, nur diese .exe).

**Regeln pro Anfrage (Netz-Listener).**
- `Host` muss eine eigene private IP (mit Netz-Port), ein in `network.hosts` eingetragener Name oder der mDNS-Name (`<mdns_name>.local`) sein, sonst 403.
- Ohne Sitzung sind nur die UI-Dateien, `GET /api/session` und `POST /api/login` erreichbar (sonst 401). Das Stream-Deck-Token gilt hier **nicht**.
- Schreibende Anfragen und der WebSocket brauchen `Origin == http://<Host>`; schreibende zusätzlich `X-CSRF-Token` = `csrf` aus Login/`/api/session` (sonst 403).
- Rollen: `admin` (alles Erlaubte) und `viewer` („nur ansehen“: lesen + WebSocket-Zustand, keine Aktionen, keine Änderungen).
- **Nur lokal** (aus dem Netz immer 403, auch als Admin): `/api/network*`, `/api/system*`, `/api/streamdeck*`, `/api/backups*`, `/api/led/probe`, `/api/levelsim*`, Autostart. Unbekannte Pfade sind ebenfalls gesperrt (Default-Deny).
- `PUT /api/config` behält immer den Abschnitt `network` (Hashes nur über die Passwort-Endpunkte); aus dem Netz zusätzlich `api`. Config-GET/Export zeigen Hashes als `"***"`.

**Sitzung.** Cookie `gxb_session` (HttpOnly, SameSite=Strict, Path=/; kein `Secure`, da reines HTTP). Inaktivitäts-Ablauf `session_hours` (Standard 12), absolut 7 Tage. Sitzungen liegen nur im Speicher: ein Neustart der Bridge beendet alle.

**Sperre.** 5 Fehlversuche je Client-IP in 10 min → 15 min Sperre (429 + `Retry-After`); 40 Fehlversuche insgesamt → 5 min globale Sperre. Fehlversuche kosten ~400 ms und werden im Log vermerkt.

| Endpunkt | Wo | Beschreibung |
|---|---|---|
| `GET /api/session` | beide | `{authenticated, role?, local, csrf?}` |
| `POST /api/login` `{password}` | Netz | Setzt Cookie; `{ok, role, csrf}`; 401 falsch, 429 gesperrt |
| `POST /api/logout` | Netz | Beendet die eigene Sitzung, löscht das Cookie |
| `GET /api/network` | lokal | Status: `enabled, port, hosts, mdns, mdns_name, session_hours, password_set, viewer_password_set, addresses[{ip,adapter,url}], listening[], errors[], mdns_active, urls[], sessions[], firewall{enable[],disable[]}, exe` |
| `PUT /api/network` | lokal | Teilweise: `enabled, port, hosts, mdns, mdns_name, session_hours`. Einschalten nur mit gesetztem Passwort (422); Ausschalten beendet alle Sitzungen |
| `POST /api/network/password` `{role: admin\|viewer, password}` | lokal | Mindestens 10 Zeichen, Argon2-Hash; Rollen müssen verschiedene Passwörter haben; beendet Sitzungen dieser Rolle |
| `DELETE /api/network/password/viewer` | lokal | Entfernt den Nur-Ansicht-Zugang |
| `DELETE /api/network/sessions` | lokal | Alle Sitzungen widerrufen |
| `DELETE /api/network/sessions/:short` | lokal | Eine Sitzung widerrufen (`short` aus der Liste) |

Alle Antworten tragen `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer` und eine strikte CSP; `/api/*` zusätzlich `Cache-Control: no-store`.


## Ziel-Aktionen (`type: "target"`)
Tasten, Encoder, Stream Deck und Weboberfläche können Wave-Link-Ziele direkt steuern. Ziele werden über ihre **Namen** in Wave Link angegeben (Groß/Klein egal), nicht über IDs.

```json
{"type":"target",
 "target": {"kind":"cell","channel":"Chat Mic","mix":"Stream Mix"},
 "op": {"op":"mute","mode":"toggle"},
 "long_press_all": true,
 "direct_monitor": null}
```
- `target.kind`: `cell` (Kanal × Mix), `row` (Kanal: **Kanal-Master** in Wave Link, wirkt in allen Mixen), `column` (Mix: **Mix-Master**), `set` (`cells: [{channel, mix}]`, 1–32 Zellen).
- `op`: `{"op":"mute","mode":"on|off|toggle|hold"}`, `{"op":"set","value":0..1}`, `{"op":"step","delta":-1..1}` (Encoder: je Rastung), `{"op":"toggle2","a":0..1,"b":0..1}` (steht das Ziel bei `a`, geht es auf `b`, sonst auf `a`).
- `phase` (nur beim Auslösen): `tap` (Standard), `down`, `up`. Stream Deck sendet `down`/`up`; GoXLR-Tasten verfolgt die Bridge selbst. `hold` = stumm solange gedrückt, beim Loslassen kommt der vorherige Zustand zurück; ein `tap` auf `hold` schaltet um.
- `long_press_all`: 0,5 s halten = der ganze Kanal (Kanal-Master) überall stumm; kurz drücken wirkt dann beim Loslassen; der nächste kurze Druck hebt „überall stumm“ auf.
- `direct_monitor`: `true`/`false`/`null` (Standard: mit, wenn der ganze Kanal stumm wird: Zeile oder langes Drücken). Gilt nur im Monitoring-Modus `direct` und nur für den Mikrofon-Kanal; nur ein so gesetztes Stumm wird so auch wieder aufgehoben.
- Die Zelle Mikrofon × Monitor-Mix gehört im Modus `direct` der Bridge (sie hält sie stumm). Ein Stumm für diese Zelle wird zum Nutzer-Stumm des Direkt-Signals (`monitoring.user_mute`), die Wave-Link-Zelle bleibt unverändert.
- Zustand: `POST /api/target/state` `{"targets":[TargetSel, …]}` (höchstens 64) → `{"states":[{"state":"muted|unmuted|mixed","all":true|false,"level":0..1}|{"error":"…"}]}` (`all`: überall stumm durch langes Drücken, dann ist auch eine Zelle `muted`); per WebSocket `{"type":"target_state","id":…,"targets":[…]}` → `{"type":"target_state","id":…,"states":[…]}`. Im Netz für „Nur Ansicht“ erlaubt (lesend).
- `slot.mute.toggle` auf einer GoXLR-Taste: wirkt beim Loslassen, 0,5 s halten = der Kanal überall stumm (blinkt), der Fader bleibt stehen. Über API und Stream Deck schaltet die Aktion sofort um.
- `monitoring.device_mute_on_all` (Standard `false`): Solange der Wave-Link-Master des Mikrofons stumm ist, ist auch der Mic-Kanal am GoXLR stumm; Zustand in `monitoring.device_muted` des Snapshots.
- Tasten-LED: stumm = rot, teilweise stumm = orange, überall stumm durch langes Drücken = rot blinkend, sonst aus (gedimmt); `set`/`toggle2`: an, wenn der Wert (bzw. B) erreicht ist.


## Farben (`lighting`)
- `lighting.scheme`: `accent`, `muted`, `mixed`, `neutral` (`#RRGGBB`), `off_style` (`dimmed|bright|dark`).
- `lighting.elements`: je Taste (Namen wie in `buttons`) sowie `Logo`, `EncoderPitch|Gender|Reverb|Echo`, `Scribble1..4`, alle Felder optional: `on`, `off`, `mixed`, `blink2`, `knob`, `off_style`, `fixed` (`on|off`, nur Tasten ohne Belegung).
- `lighting.templates`: Name → `{scheme, elements}`, höchstens 50.
- Am Gerät testen: `POST /api/lighting/test` `{"lighting":…,"state":"auto|on|off|blink","seconds":1..30}`, beenden mit `DELETE`. Speichert nichts, endet von selbst.

## Fader-Latenz (nur lokal)
- `POST /api/latency` `{"action":"start|stop"}`, `GET /api/latency`: misst mit, während Fader bewegt werden; Abschnitte je Anzahl, Mittel, Median, 95 %, Maximum in ms.
- `POST /api/latency/run` `{"slot":0..3,"seconds":1..15,"delta":4..30}`: Messfahrt, der Motor bewegt den Fader in kleinen Schritten, der Pegel geht den normalen Weg an Wave Link, danach sind Pegel und Fader wie vorher.
- `timing.fader_events` (Standard `true`, wirkt nach Neustart): Fader auf Treiber-Benachrichtigung lesen, sonst alle 15 ms abfragen. `timing.send_interval_ms` Standard 16.

## GoXLR dunkel bei Standby/Shutdown (`display.dark_on_sleep`, `display.dark_on_lock`)
- `display.dark_on_sleep` (Standard `true`): vor Standby, Ruhezustand, Herunterfahren, Neustart und Abmelden gehen alle LEDs aus (Farbtabelle schwarz, Tasten gedimmt), die Scribbles werden leer, das Ersatzsignal stoppt.
- `display.dark_on_lock` (Standard `false`): auch bei Bildschirmsperre und Bildschirm aus.
- `display.dark_faders_down` (Standard `true`): beim Abdunkeln fahren die vier Motorfader auf 0, beim Aufwachen auf die vorherige (bzw. inzwischen aus Wave Link gemeldete) Position zurück. Wave Link wird dabei nicht verändert.
- Beim Aufwachen: Konfiguration neu schreiben (`device.reapply`), Wave Link neu verbinden, Anzeige vollständig neu schreiben; nach Entsperren/Bildschirm an nur die Anzeige.
- `POST /api/power/simulate` `{"event":"suspend|resume|end_session|lock|unlock|display_off|display_on"}` (nur lokal): führt genau das aus, was die Bridge bei diesem Windows-Ereignis tut, ohne den PC schlafen zu legen. `end_session` dunkelt nur ab (beendet nichts). Antwort `{"ok":true,"dark":bool}`.
- Log: „<Anlass>: GoXLR abgedunkelt in N ms, Ersatzsignal gestoppt“, „<Anlass>: Anzeige wird wiederhergestellt“, „Nach dem Standby: …“, beim Herunterfahren „Windows beendet die Sitzung: Aufräumen fertig nach N ms“.

## Updates (nur lokal)

- `GET /api/update` → `{ check, current, repo, latest, url, available, checked_at, error }` (`checked_at` in Unix-Sekunden, `latest` ohne „v“).
- `POST /api/update` mit `{ "check": bool }` schaltet die tägliche Prüfung, `{ "now": true }` prüft sofort im Hintergrund; Antwort wie GET.
