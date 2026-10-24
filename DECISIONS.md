# DECISIONS

Entscheidungen, die ich ohne Rückfrage getroffen habe (Nachtlauf 2026-10-24).

## D1 Kein git, stattdessen ZIP-Snapshots
Git ist nicht installiert und steht nicht auf der Liste der erlaubten Installationen
("sonst nichts systemweit ändern"). Nach jedem Schritt entsteht ein Snapshot des Projekts
(ohne `target`, `node_modules`) unter `.snapshots\<schritt>.zip`. Wer git möchte: `winget install Git.Git`,
`git init`, `.snapshots`, `target`, `node_modules` in `.gitignore`.

## D2 Node.js per winget
Erlaubt laut Auftrag (Node.js LTS). Wird für Weboberfläche (Vite) und Stream-Deck-Plugin gebraucht.

## D3 Konfiguration: config.json statt config.toml
Eine Datei `config.json` mit `schema_version` (JSON, weil die Weboberfläche und die API dieselben Typen
verwenden). Eine vorhandene `config.toml` (Gerätesektion aus Meilenstein 1b) wird beim ersten Start importiert
und danach nicht mehr gelesen. Datei liegt im Projektordner bzw. neben der exe (nie im Arbeitsverzeichnis).

## D4 Engine als reine Zustandsmaschine
`engine.rs` kennt weder Geräte noch Uhr: Ereignisse + Zeitpunkt rein, `Effect`s raus. Die Adapter
(GoXLR, Wave Link, API) sind dünn. Mocks für die Tests sind daher einfach Ereignisse/Effekte (30 Unit-Tests).

## D5 Fader-Regeln
- Motorfahrt: Messwerte bis `motor_settle_ms` (700 ms) nach einem Motorbefehl gelten als Fahrt und werden nicht an Wave Link gesendet.
- Totband: Änderungen < 2 Fader-Schritte gegenüber der zuletzt bekannten Position werden ignoriert (Jitter), außer an den Anschlägen 0/255.
- Von Hand bewegt = `touched` für `touch_timeout_ms` (1500 ms): Wave-Link-Änderungen fahren den Motor in dieser Zeit nicht;
  danach holt der Motor nach (falls Wave Link abweicht).
- Echo: gesendete Pegel werden 2,5 s gemerkt; Wave-Link-Events mit gleichem Pegel (±0,008) sind Echo und fahren den Motor nicht.
- Senden an Wave Link: je Slot höchstens alle `send_interval_ms` (40 ms), der neueste Wert gewinnt (Tick sendet den Rest).
- Slot ohne Ziel fährt beim Gruppenwechsel auf 0.

## D6 view.toggle
Wechselt auf die in der Gruppe konfigurierte `alt`-Gruppe (Spalten- <-> Zeilenansicht je nach Gruppentyp). Ohne `alt` passiert nichts
(Logeintrag). Das ist vorhersagbarer als eine automatische Transposition.

## D7 Standardgruppen
Beim ersten Wave-Link-Kontakt werden die drei leeren Standardgruppen einmalig gefüllt: g1 = Mix 1 mit den ersten
4 Software-Kanälen, g2 = Mix 2 mit denselben Kanälen, g3 = erster Kanal über die Mixe (Typ Kanal). Danach nie wieder automatisch.
Standardtasten: Sampler-Bank A/B/C = Gruppe 1/2/3, Mute-Tasten unter den Fadern = `slot.mute.toggle`.

## D8 Wave-Link-Pegel-Events nicht verfügbar
`levelMeterChanged` lässt sich in Revision 2 nicht abonnieren (alle getesteten Parameterformen abgelehnt).
Pegelanzeige auf LEDs/Scribbles bleibt Roadmap; der GoXLR-Mikropegel kommt vom Gerät selbst.

## D9 LEDs und Scribbles: Formate aus dem Utility, nicht visuell geprüft
Farbkarte 520 Byte (Firmware >= 1.3.40, deine ist 1.4.3), 4 Byte je Farbe, Reihenfolge Blau, Grün, Rot, 0 (aus `Colour::to_reverse_bytes`
abgeleitet, nicht sicher). Tastenzustände: 24 Byte in Bit-Reihenfolge (an = Colour1 hell, aus = DimmedColour1). Scribble: 1024 Byte
(8 Seiten x 128 Spalten, Bit 0 = oberer Pixel), helle Pixel = 1-Bit = helle Schrift auf dunklem Streifen; stumme Slots werden invertiert dargestellt.
Text wird mit GDI (Segoe UI fett, nicht geglättet) gerendert. Die Schreibbefehle liefen fehlerfrei, ob Farben/Schrift richtig aussehen kann
nur du sehen (siehe MORGEN.md). Ältere Firmware (< 1.3.40, 328-Byte-Karte) wird nicht beleuchtet (kein Fehler, nur keine LEDs).
LED-Schema: Mute-Taste = rot hell wenn stumm, sonst Slot-Farbe gedimmt; Gruppentaste = hell wenn aktiv; gebundene andere Tasten grau gedimmt; unbelegte aus.

## D10 Mikrofonpegel in der API als Prozent
`goxlr.mic_level` = Rohwert 0..4095 linear auf 0..100. Beim Sprechen sah ich bisher nur Werte um 0..4 (ich habe nicht gesprochen);
die Skala ist eine Annahme und muss mit deinem PodMic geprüft werden.

## D11 Sicherheit der lokalen API
Host-Header-Prüfung für alles (127.0.0.1:Port / localhost:Port), fremde Origin immer 403 (auch mit Token), `/api/*` nur mit Token
oder erlaubter Origin oder `Sec-Fetch-Site: same-origin|none`. Token aus `BCryptGenRandom`, Vergleich in konstanter Zeit, im Log nie ausgegeben.
Die Pipe `\\.\pipe\goxlr-bridge` lehnt Remote-Clients ab und wird als erste Instanz angelegt (kein Squatting).

## D12 Tests der Weboberfläche
Der Web-Subagent hatte keinen Browser. Ich habe die UI mit headless Chrome (eigenes Temp-Profil) per DevTools-Protokoll
(`tools\shoot.mjs`) gegen den echten Server geprüft: alle Seiten laden mit echten Daten, keine Konsolenfehler. Einziger Fehler: die
SVG-`viewBox` des Geräteschemas war zu klein (behoben). Der vom Subagent gestartete Mock-Server auf Port 47800 wurde beendet (nur dieser Prozess).

## D13 Dependencies
Rust: tokio, axum (WebSocket), rust-embed, mime_guess, serde/serde_json, toml (nur Import der alten config.toml), tungstenite, libloading, windows-sys.
Node: nur im Projekt (`web\node_modules`, `streamdeck\node_modules`). Der Web-Build wird im Release in die exe eingebettet (im Debug-Build
liest rust-embed `web\dist` zur Laufzeit von der Platte).

## D14 Wave-Link-Zellen, die es nicht gibt
Ist ein Kanal nicht in einem Mix (kein Zelleneintrag), bleibt `level` leer und der Fader fährt beim Gruppenwechsel auf 0 (nicht davor, solange die
Matrix noch nicht geladen ist). Schreibzugriffe auf so eine Zelle würden von Wave Link möglicherweise abgelehnt; das wird im Log als Warnung gezeigt.

## D15 Offene Punkte ohne Entscheidung des Nutzers
- Gain 50 / Kopfhörer 100 sind die zuletzt von dir getesteten Werte aus der alten config.toml und wurden übernommen, nicht erhöht.
- Das Gerät wird bei jeder Verbindung voll initialisiert (inkl. Soft-Reset), wie vom Utility bei kaltem Start; im laufenden Betrieb nur nach erkanntem Reset.
