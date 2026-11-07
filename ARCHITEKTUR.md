# ARCHITEKTUR – Windows-Zugriff auf die GoXLR (Weg c)

Quelle (nur Referenz, MIT-Lizenz, © 2022–2024 Craig McLure, Nathan Adams):
`goxlr-utility/usb/src/device/tusb/{device.rs,tusbaudio.rs}`. Wird Code übernommen, bleibt der
MIT-Lizenzhinweis erhalten (siehe `THIRD-PARTY.md`, falls angelegt). Das Utility ist keine
Laufzeitabhängigkeit.

## Idee

Der TC-Helicon-Treiber (nur der Treiber, nicht die App) bringt eine User-Mode-DLL mit, die
Vendor-/Class-Requests an Interface 0 durchreicht. Wir laden diese DLL dynamisch und rufen sie
auf. Weder WinUSB noch libusb noch Zadig.

## DLL

- Pfad: Registry `HKCR\CLSID\{024D0372-641F-4B7B-8140-F4DFE458C982}\InprocServer32\` (Standardwert).
- Fallback: `C:/Program Files/TC-HELICON/GoXLR_Audio_Driver/W10_x64/goxlr_audioapi_x64.dll`
- Geladen zur Laufzeit (libloading / `LoadLibrary`). Alle Exporte `extern "C"` (x64).
- Erwartete API-Version: 12.5, 11.5 oder 7.5 (sonst nur Warnung).

## Exporte (alle `TUSBAUDIO_…`)

| Funktion | Signatur (aus dem Utility abgeleitet) |
|---|---|
| `GetApiVersion` | `() -> {u16 major, u16 minor}` |
| `EnumerateDevices` | `() -> u32` (Status) |
| `GetDeviceCount` | `() -> u32` |
| `OpenDeviceByIndex` | `(u32 idx, *mut u32 handle) -> u32` |
| `CloseDevice` | `(u32 handle) -> u32` |
| `GetDeviceInstanceIdString` | `(u32 handle, *u16 buf, u32 len) -> u32` |
| `GetDeviceProperties` | `(u32 handle, *mut Properties{vendor_id,product_id,…}) -> u32` |
| `ClassVendorRequestOut` | `(handle, 1, 0, request, value, index, u16 len, *const u8 data, *mut u8 out, 64) -> u32` |
| `ClassVendorRequestIn` | `(handle, 1, 0, request, value, index, u16 len, *mut u8 buf, *mut u8 out, 64) -> u32` |
| `RegisterDeviceNotification` | `(handle, u32::MAX, HANDLE event, 0) -> u32` |
| `ReadDeviceNotification` | `(handle, *const u32 0, *mut u8 buf, 1024, *mut u32 len) -> u32` |
| `StatusCodeStringA` | `(u32) -> *const c_char` |
| `GetDriverInfo` | `(*mut DriverInfo) -> u32` |

Verifiziert an der echten DLL (5.57, 2026-10-24):
- `out[0..4]` = LE-u32 „bytes transferred“ (OUT: 16 bei 16 gesendeten Byte, IN: 16 bei 16 gelesenen).
  Der letzte Parameter (64) ist die Größe des `out`-Puffers.
- Feste Argumente `1, 0` (Vendor, Empfänger Interface) funktionieren wie angenommen.
- `Properties`: die ersten zwei i32 sind VID/PID (funktioniert mit 4096-Byte-Puffer).
- Command-Index: nach `ResetCommandIndex`/Init zählt das Gerät ab **1**, also vor dem Senden hochzählen.
- `IN req3` ohne anstehende Antwort liefert `TSTATUS_USBD_STATUS_STALL_PID (0xEF000004)` (normal).
- Noch offen: Class-Request für die Sample-Rate (`0x0100/0x2900`, 48 kHz) – die Funktion
  `ClassVendorRequestOut` unterscheidet Typ/Empfänger über die zwei festen Argumente, Werte unbekannt.

## Geräteerkennung

`EnumerateDevices` → `GetDeviceCount` → je Index `OpenDeviceByIndex` + `GetDeviceInstanceIdString`
(UTF-16) + `GetDeviceProperties` (VID/PID) + `CloseDevice`. Der Instance-ID-String ist die Kennung.
Hotplug: Utility pollt `CM_Get_Device_Interface_List` mit der GUID oben im Sekundentakt.

## Befehlsframing (identisch zur libusb-Variante)

- Senden: `OUT request=2, value=0, index=0`, Daten = 16-Byte-Header + Body.
  Header LE: `[0..4] command_id u32`, `[4..6] body_len u16`, `[6..8] command_index u16`, Rest 0.
- Antwort: `IN request=3, value=0, index=0, 1040 Byte`; erste 16 Byte = Header (gleiches Layout),
  Rest = Daten. Passt der Index nicht, `ResetCommandIndex` senden und einmal wiederholen.
- Command-Index zählt hoch, Wrap bei `u16::MAX`.

## Init-Sequenz (Windows)

1. 2 s warten (Kalibrierung), Gerät öffnen.
2. Notification-Event registrieren (siehe unten).
3. `IN request=0, value=0, index=0, 24 Byte`: aktiviert das Vendor-Interface (initialisiert auch
   das Audio unter Windows – genau das wäre die Erklärung für Code 10 ohne Treiber).
4. `OUT request=1, 0, 0, leer`: Soft-Reset; auf das „data ready“-Event warten.
5. `IN request=3, 1040 Byte` lesen (Reset-Antwort).

## Events

`CreateEventA` + `RegisterDeviceNotification`; Schleife mit `WaitForSingleObject(event, 500)`,
dann `ReadDeviceNotification` leeren. Pakete mit 6 Byte: `[1,1,1]` = Antwortdaten bereit,
`[1,1,0]` = Button-/Fader-Änderung (danach `GetButtonStates` abfragen). Statuscode `3992977442`
= Queue leer. Fehler `TSTATUS_INVALID_HANDLE` (`3992977480`) → Handle neu öffnen.

## Bekannte Fallen im Utility (nicht übernehmen)

- Notification-Puffer: Zeiger auf den `Vec`-Header statt auf die Daten (`&buffer as *const _`) – korrekt: `as_mut_ptr()`.
- `GetDeviceInstanceIdString` schreibt in nicht initialisierten Speicher (`with_capacity` + Länge 0).
- Von der Antwort gemeldete Länge wird nicht gegen die angeforderte geprüft.

## Plan für `goxlr-bridge`

```
goxlr-bridge/
  src/tusb.rs      # FFI-Schicht (libloading), sichere Wrapper, Event-Thread
  src/protocol.rs  # Framing, Command-IDs, GetButtonStates, Fader setzen
  src/main.rs      # Meilenstein 1: Konsole
  (später) src/wavelink.rs   # WebSocket/JSON-RPC
```

## Stand Meilenstein 1b/2 (2026-10-24)

### Gerät
- Firmware 1.4.3 (build 110): Submixe unterstützt (>= 1.4.2.107), aber kein Mix2 (Full ab 1.5.0),
  daher 22-Byte-Routingtabellen (Slot `0x20` = geroutet, je Input eine Tabelle für L und R).
- Mic-Gain: `u16` in dB, gültig 0..=72 für Dynamic/Condenser/Jack (Utility-Validierung); Wert im
  Body als 16.16 (`[0,0,lo,hi]`, Key 0x001 Dynamic, 0x002 Condenser, 0x003 Jack, MicType = Key 0x000).
  Gemessen: 40 -> 50 brachte nur ca. +2 dB am Windows-Pegel, Ursache offen. 100 liegt außerhalb des Bereichs.
- Command-Index zählt ab 1; ein frisch geöffnetes Handle sieht einen fortlaufenden Gerätezähler
  (Resync per `ResetCommandIndex` genügt, kein Soft-Reset nötig).
- Öffnen und Lesen löscht die Konfiguration nicht (getestet).

### Prozessmodell
- `run` besitzt das Gerät (Mutex `Local\goxlr-bridge-single-instance`), initialisiert voll (inkl.
  Soft-Reset), schreibt `config.toml`, schreibt neu nach Verbindungsverlust oder Index-Resync.
- Named Pipe `\\.\pipe\goxlr-bridge` (nur lokal): `status`, `info`, `watch`, `level [s]`.
  `monitor`/`level`/`probe`/`status` fragen sie ab; ohne `run` öffnen sie das Gerät direkt
  (Init nur, wenn es nicht antwortet). `apply`/`move`/`assign` verweigern sich bei laufendem `run`.
- `config.toml` wird neben der exe bzw. in deren Elternordnern gesucht, nicht im Arbeitsverzeichnis.

### Wave Link 3 (3.5.0, Interface-Revision 2)
- Port: `%LOCALAPPDATA%\Packages\Elgato.WaveLink_g54w8ztgkx496\LocalState\ws-info.json` (`{"port":N}`),
  Fallback 1884..1893. `ws://127.0.0.1:<port>`, Header `Origin: streamdeck://`, JSON-RPC 2.0.
- Gelesen: `getApplicationInfo`, `getInputDevices`, `getOutputDevices`, `getChannels`, `getMixes`.
- Abweichung zur Community-Spezifikation: Kanal-Mixe nutzen `id` statt `mixId`.
- Mixe: `Personal Mix` = `PCM_IN_01_V_00_SD1`, `Chat Mix` = `PCM_IN_01_V_04_SD3`.
- Ohne `setSubscription` kommen im Ruhezustand keine Notifications (6 s getestet).
- Quellen: github.com/Agash/WaveLink.Client (PROTOCOL.md), Stream-Deck-Plugin-Verhalten, inoffiziell.

### Wave Link 3 Events und Schreibzugriff (getestet 2026-10-24, Revision 2)
- `setSubscription {"focusedAppChanged":{"isEnabled":true}}` funktioniert. `levelMeterChanged` wird in
  Revision 2 mit allen getesteten Parameterformen (`type` channel/mix/input/output/all/"", `id` all, `subId`)
  abgelehnt (-32602); nur das Abschalten wird akzeptiert. Pegel-Events sind damit vorerst nicht verfügbar.
- Ohne Abonnement kommen die `*Changed`-Events für Zustandsänderungen trotzdem (kein Abo nötig).
- `setChannel` (partiell): `{id, level?, isMuted?, mixes:[{id, level?, isMuted?}]}`. Antwort = die gesendeten Felder.
  Ein Kanal-Level (`level`) ist der Kanal-Master, `mixes[].level` der Pegel des Kanals in einem Mix (Matrix-Zelle).
- Notification nach jeder Änderung (auch nach eigenen = Echo): `channelChanged {id, name, type, <geänderte Felder>}`;
  bei Mix-Änderung enthält `mixes` den vollständigen Eintrag der geänderten Zelle `{id, isMuted, level}`.
  Mehrere Felder in einem Aufruf können als getrennte Events ankommen.
- `focusedAppChanged {id, name}`.
- Ausgangszustand nach dem Test wiederhergestellt und verifiziert (Music, Voice chat).

## Gesamtarchitektur (Nachtlauf 2026-10-24)

```
 GoXLR (USB, TC-Helicon-Treiber-DLL)          Wave Link 3 (WebSocket JSON-RPC)
        |  goxlr_adapter.rs (ControllerDevice)       |  wl_adapter.rs (AudioBackend)
        |  Events: Fader, Tasten, Encoder, Pegel      |  Events: Matrix, channelChanged, mixChanged
        v                                             v
   +---------------------- Bus (mpsc<Msg>) ----------------------+
   |                         app.rs: Core-Thread                  |
   |   engine.rs  Zustandsmaschine (pure): Ereignis + Zeit -> Effects           |
   |   model.rs   Config/Gruppen/Slots/Kurven/Actions + Validierung            |
   |   configstore.rs  config.json: Migration, atomar speichern, Backups       |
   +-----------------------------+---------------------------------+
        Effects: ControllerCmd -> GoXLR, AudioCmd -> Wave Link, Publish -> Snapshot
                                  |
                  api.rs (axum, 127.0.0.1:47800): REST + WebSocket + eingebettete Weboberfläche (web\dist)
                                  |
                  Frontends: Weboberfläche (web\), Stream-Deck-Plugin (streamdeck\), CLI (ipc-Pipe), Tray (tray.rs)
```

- Neuer Controller: `ControllerDevice` implementieren (`session` blockiert, sendet `ControllerEvent`, nimmt `ControllerCmd`), in `app.rs` starten.
- Neues Mischpult: `AudioBackend` implementieren (`session`, `AudioEvent`/`AudioCmd`), in `app.rs` starten.
- Neue Action: Variante in `model::Action`, Behandlung in `Engine::action`, Eintrag in `api::registry()`; Tasten, Encoder, Stream Deck, Web und API
  nutzen sie sofort.
- Konfiguration: `schema_version` + `configstore::migrate` (ein Schritt je Version); Validierung nur in `Config::validate`.
- Module: `tusb` (FFI zur Treiber-DLL), `protocol` (Whitelist + Framing), `device` (Request/Response), `setup` (Startkonfiguration),
  `led` (Farbkarte, Tastenzustände, Scribble-Bitmaps via GDI), `ipc` (Named Pipe für CLI-Werkzeuge), `autostart`, `util`.

### Gerätezähler, Effekte und Wächter (Feedback-Runde 1)
- Antwort-Header-Index = eigener Zähler des Geräts (nicht Echo): neues Handle sieht den alten Zähler; `got <= 2 && sent >= 4` = Gerät neu gestartet; `got == sent-1` = langsam (siehe DECISIONS D16).
- Effekte neutral: `setup::NEUTRAL_EFFECTS` (Robot/Megaphone/HardTune aus, Encoder-Enabled 0xd5/0xd6/0x150/0x151 = 0, Amounts 0, Reverb/Echo -36), `SetEncoderValue(0..3, 0)`.
- Wächter: `adapters::Beats` (Herzschlag + Stelle je Thread), `app::watchdog`, Panic-Hook, `logs\goxlr-bridge.log`.
- Entwicklungsbefehle: `bench`, `effects-test`, `poke-open`, `poke-reset`, `--no-lock` (nur zum Testen neben einem laufenden `run`); Testschalter per Umgebungsvariable: `GXB_TEST_STALL`, `GXB_WATCHDOG_FAST`.

### Fader-LEDs, Monitoring und Pegel (Aufgaben 1-3)
- Monitoring: `engine.rs` (Zustand, `effective_device`, Echo-Fenster 1,2 s), `monitoring.rs` (Namen auflösen, Lautstärke = 255 * Kurve(Pegel) * 10^(Trim/20), Routing des Modus), `ControllerCmd::MicMonitor`, `Msg::Shutdown`.
- LED: `faderled.rs` (Farbformel, Validierung), `FaderLed` in `model.rs` (Auflösung Slot > Gruppe > `display.fader_led`), `engine.rs` (Gerätetest, Rate-Limit, Meter-Abos), `led.rs`/`goxlr_adapter.rs` (Farbkarte Eintrag 0/1 je Fader, `SetFaderDisplayMode`, Scribble-Cache).
- Meter: `AudioCmd::Meters` / `AudioEvent::Meter`, `wl_adapter.rs` (Abo-Abgleich, Parser). Offizielles Plugin als Referenz: `...\com.elgato.wave-link.sdPlugin\bin\plugin.js` (nicht verschlüsselt, lesbar).
- Wave-Link-Zelle im Monitor-Mix: gehört im Modus direct der Bridge (stumm), siehe DECISIONS D22.

## Pegelsimulation (Machbarkeit, Runde 3)

Idee: Die LED-Leisten sollen wie beim Original "springen". Fader 1-4 liegen auf den GoXLR-Kanälen Game, Chat, Music, Sample (nirgendwohin geroutet);
die Bridge spielt per WASAPI in die vier Windows-Geräte `Game|Chat|Music|Sample (2- TC-HELICON GoXLR)` ein leises Ersatzsignal, dessen Amplitude dem Wave-Link-Pegel des Slots folgt;
Fader-Stil Meter bzw. Verlauf+Meter. Ob das geht, hängt an zwei Fragen, die nur jemand mit Blick auf die LEDs beantworten kann (siehe unten).

### Gemessen (am echten System)
- **Wave-Link-Meter, Skala:** Ein Ton mit Amplitude 0,1 (-20 dBFS) ergab 0,658 = (60 + dBFS) / 60: die Meter laufen linear über 60 dB (-60 dB = 0, 0 dBFS = 1). Umkehrung für die Simulation: `dBFS = 60 * meter - 60`, `Amplitude = 10^(dBFS/20)`.
- **Frage 3, Update-Rate von `levelMeterChanged`:** bei dauernd wechselndem Signal (4 Hz Modulation) **19,5 Nachrichten/s** (Abstand im Mittel 51 ms, min 49, max 101); bei Stufen 10/s; bei konstantem Signal nur bei Änderung (Abstände bis über 1 s). Mehr als etwa 20 Hz ist nicht zu erwarten. Messbefehl: `goxlr-bridge levelsim-rate Game "Game (Elgato Virtual Audio)"` (spielt einen leisen Ton in einen Kanal, der in keinem Mix hörbar ist; verweigert sich, wenn der Kanal hörbar ist).
- **WASAPI aus der Bridge:** Die vier Geräte sind aus dem Bridge-Prozess sichtbar und aktiv (38 Wiedergabegeräte). Der Ton-Player (geteilter Modus, ereignisgesteuert, 60-Hz-Sinus, Amplitude hart auf 0,25 begrenzt, weiches Ein-/Ausblenden) läuft; sein Signal kam im Wave-Link-Meter an.
- **Sicherheitsprüfung live:** `goxlr-bridge levelsim-check` zeigt, was die Regeln sehen. **Befund: `Chat (2- TC-HELICON GoXLR)` ist auf diesem PC das Windows-Standardgerät (Standard und Multimedia).** Die Regeln würden den Betrieb deshalb stoppen. Vor dem Test muss das Standardgerät geändert werden (z. B. auf `System (… GoXLR)` oder ein Wave-Link-Gerät); das ist eine Windows-Einstellung, die die Bridge nie selbst ändert.
- Kein fremdes Audio aktiv auf den vier Geräten (fünf inaktive Sitzungen auf Chat, zwei auf Game/Music, eine auf Sample).

### Ergebnis der Fragen 1 und 2 (beobachtet 2026-10-24, Firmware 1.4.3)
1. **Ja, der GoXLR zeigt Pegel auch bei nirgendwohin geroutetem Kanal**, aber je nach Stil verschieden:
   - Stil **`gradient_meter`** (Verlauf + Meter): **der Balken wächst mit dem Pegel** von unten nach oben (Stufen -46 … -14 dBFS).
   - Stil **`meter`**: die **ganze Leiste** leuchtet, nur die **Farbe** ändert sich mit dem Pegel.
2. **Der GoXLR misst nach dem Fader**: bei konstantem Signal wurde der Balken kürzer, als der Fader herunterfuhr.
Folgerung: Pegelanzeige im Stil `gradient_meter`; die Amplitude folgt direkt dem Wave-Link-Pegel, die Slot-Lautstärke wird **nicht** eingerechnet (der GoXLR-Fader tut das selbst). Farben: zwei gleiche Farben ergeben einen einfarbigen Balken, Grün unten / Rot oben einen Aussteuerungs-Verlauf.
Vorher hing der Test: WASAPI-Aufrufe aus dem Bridge-Prozess (in dem auch die TC-Helicon-Treiber-DLL lebt) blieben schon beim Aufzählen der Geräte stehen, aus einem eigenen Prozess klappen sie sofort. Seitdem läuft alles Windows-Audio im Hilfsprozess `goxlr-bridge audio-helper` (`audio_helper.rs`: eine JSON-Zeile je Anfrage/Antwort über stdin/stdout; schließt die Bridge, endet der Hilfsprozess und mit ihm jeder Ton). Die genaue Ursache des Hängens ist nicht gemessen (kein Debugger), nur der Unterschied.

### Betrieb (Teil A, `display.level_sim`)
- Engine: pro Slot `ls_follows` = Simulation an, Pegel-Stil (`meter`/`gradient_meter`), Ziel vorhanden. Amplitude = `levelsim_amplitude(meter)` = 0,2 · 10^((60·m − 60)/20) (Wave-Link-Vollaussteuerung landet bei -14 dBFS, der getesteten Obergrenze). Stummes Ziel, leerer Slot, anderer Stil: 0. Wechsel der Quelle (Gruppe, Seite, Ziel): 150 ms Stille (`LEVELSIM_SWITCH_GAP`), danach weiches Einblenden; Meterwerte nicht mehr abonnierter Ziele werden verworfen (kein stehenbleibender alter Pegel). Es bleiben immer genau vier Töne, egal wie viele Gruppen.
- Runner (`levelsim::run_live`, eigener Thread): hält den Hilfsprozess, startet die vier Töne erst, wenn alle Regeln erfüllt sind; prüft billige Regeln alle 100 ms, Windows-Regeln jede Sekunde; bei Verstoß sofort Stille, Warnung im Log und im Snapshot (`levelsim.problems`, Übersicht), automatischer Neustart, sobald alles wieder passt. Nach einem GoXLR-Reset bleibt er still, bis die Bridge die Gerätekonfiguration neu geschrieben hat (`ResetGate`).
- Konfiguration: Einschalten nur, wenn Game/Chat/Music/Sample im Routing nirgendwohin gehen (Validierung); die Fader liegen dann fest auf diesen vier Kanälen. Der Machbarkeitstest verweigert sich, solange `level_sim` an ist.

### Sicherheitsregeln (umgesetzt in `levelsim.rs`, getestet, vor und während des Abspielens)
- Routing der vier Kanäle in der Konfiguration leer; zusätzlich schreibt die Bridge für die Simulation selbst eine Gerätekonfiguration ohne diese Routen (`levelsim::apply`).
- GoXLR verbunden; kein GoXLR-Reset seit Beginn (nach einem Reset ist das Routing unbekannt); das Gerät hat die Konfiguration bestätigt (Zähler `device_applies`) bevor ein Ton startet.
- Keines der vier Geräte ist Windows-Standardgerät (Standard, Multimedia, Kommunikation).
- Kein anderes Programm gibt auf den vier Geräten Audio aus (aktive Sitzungen anderer Prozesse, per `IAudioSessionManager2`).
- Jede Regelverletzung stoppt das Abspielen sofort (Player wird beendet, Signal blendet in 30 ms aus), schreibt eine Warnung ins Log und stellt die Geräte- und Fader-Konfiguration wieder her (`Cleanup`).
- Signal: 60-Hz-Sinus, Amplitude hart auf 0,25 (-12 dBFS) begrenzt; Testamplituden bis 0,2 (-14 dBFS), `--max <Amplitude>` begrenzt weiter.

## Feste Belegung (Runde 4, Teil B)
Siehe Tabelle in API.md („Feste Belegung“). Umsetzung: `belegung.rs` (rein, getestet): `routing(io)` → Routing ohne Monitoring-Anteil; `expand(device)` → vollständige Gerätekonfiguration; `monitoring::device_for` ergänzt im Modus Direct `mic → headphones` (und `→ line_out`, wenn Line Out den Kopfhörer kopiert und `mic_monitor` an ist); `levelsim::apply` setzt bei eingeschalteter Pegelanzeige die vier Kanäle auf 255. Reihenfolge in der Engine: `expand` → Monitoring → Pegelanzeige. Prüfung beim Laden/PUT: `belegung::check` (Fader fest, Routing = Belegung, io-Pegel nicht in `volumes`, Rückkopplungsregel).

## Fader nach Wave Link: Weg und Messung

Weg heute: Treiber meldet „Eingabe geändert“ (eigener Thread, `notify.rs`) → GoXLR-Thread liest die Werte sofort, noch vor Anzeige-Schreibbefehlen (`goxlr_adapter.rs`) → Kern (`engine.rs`, erster Wert sofort, danach höchstens alle 16 ms der neueste) → Wave-Link-Thread, den ein Befehl sofort weckt (`wl_adapter.rs`, je Ziel wartet nur der neueste Wert auf die Antwort des vorigen). 100 ms Sicherheitslesen, falls eine Meldung ausbleibt. Gemessen wird mit `latency.rs` (API.md).

**Ablauf:** Messfahrt `POST /api/latency/run` auf Fader 3 (Game), 6 s, kleine Motorschritte alle 200 ms, Pegel danach wiederhergestellt. Alle Werte in ms, am 2026-11-07.

| Abschnitt | Vorher, Median / 95 % / Max | Nachher, Spiel läuft: Median / 95 % / Max | Nachher, Spiel beendet: Median / 95 % / Max |
|---|---|---|---|
| Treiber meldet bis Wert gelesen | 30,7 / 97,1 / 97,1 | 3,3–4,9 / 4,4–10,5 / 13,9 | 3,3–3,4 / 4,4–4,5 / 6,7 |
| davon Anfrage ans Gerät | 18,5 / 35,0 / 35,0 | 3,3–4,3 / 4,4–7,0 / 12,9 | 3,3–3,4 / 4,2–4,5 / 6,7 |
| in den Kern | nicht auswertbar (Messfehler) | 0 / 0,1–0,5 / 1,6 | 0 / 0 / 0 |
| Warten auf den Sendetakt | 0 / 57,6 / 57,6 | 0 / 15,1–19,0 / 30,2 | 0 / 19,9–21,9 / 26,3 |
| Warteschlange und Wave-Link-Thread | 13,4 / 29,4 / 29,4 | 0,1 / 0,2–0,6 / 1,2 | 0,1 / 0,1–0,2 / 0,2 |
| **Gesamt bis an Wave Link geschrieben** | **79,6 / 115,3 / 115,3** | **4,3–6,3 / 18,5–30,3 / 34,1** | **3,7 / 22,7–25,2 / 30,0** |
| Antwort von Wave Link | 33,9 / 53,4 / 53,4 | 15,3–15,4 / 24,7–31,4 / 57,8 | 15,0–15,4 / 24,5–25,0 / 26,5 |
| Gesamt bis Wave Link geantwortet hat | 126,3 / 147,7 / 147,7 | 24,2–27,0 / 38,4–65,1 / 88,1 | 18,6–22,8 / 38,1–40,6 / 45,2 |
| Proben | 5 | 47, 46, 41 | 101, 81, 99 |
| Fortnite und OBS | beide liefen | beide liefen | OBS lief; Fortnite war beim Prüfen nach den Läufen beendet, der genaue Zeitpunkt ist nicht bekannt |

Spannen: kleinster und größter Wert der drei Läufe; beim Maximum der größte.

**Einordnung, ehrlich:**
- **Ziel erreicht:** Unter 30 ms bis an Wave Link im Median und 95 % weit überwiegend; das Maximum lag im Spiel mit 34 ms knapp darüber. Die hohen Werte sind der gewollte Sendetakt (ein Wert wartet, damit Wave Link nicht geflutet wird).
- **Wave Link ist jetzt der größte Abschnitt.** Seine Antwort dauert im Median rund 15 ms, unter Last im Maximum 58 ms (bei den ersten Läufen dieser Fassung auch 99 ms), und darauf hat die Bridge keinen Einfluss. Bis Wave Link geantwortet hat, liegen 95 % bei 38 bis 65 ms, das Ziel gilt also nur bis „an Wave Link geschrieben“. Die Antwort ist eine Obergrenze: Wann der Pegel im Ton wirkt, misst das nicht.
- **Vergleich mit Vorbehalt:** Die Vorher-Messung hat nur 5 Proben, weil die Totzone damals die kleinen Motorschritte schluckte; heute zählt in der Messfahrt jede Ablesung. Sie ist ein Größenordnungs-Vergleich, keine Statistik. Die Motorfahrt ist außerdem nicht dieselbe wie eine Hand.
- **Mögliche Stockungen unter Last:** Passiv mitgemessen ergaben vier echte Bewegungen der alten Fassung im Spiel 1,3 bis 2,2 s bis Wave Link (Median 1,6 s), dabei auch 412 ms Antwort von Wave Link und 588 ms Geräteanfrage. Das waren einzelne Stockungen; parallel liefen teils meine Build-Läufe, die Ursache ist nicht geklärt. Mit der neuen Fassung liegen noch keine echten Handbewegungen vor (Seite System, „Fader-Latenz messen“).

