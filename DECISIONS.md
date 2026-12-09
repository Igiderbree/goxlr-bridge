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

## D16 Index-Mismatch / "GoXLR wurde zurückgesetzt" (Feedback-Runde 1)
Gemessen: Große Schreibbefehle (Farbkarte 520 B, Scribbles 1024 B) antworten in 4-5 ms, GetButtonStates in 3 ms. "Zu langsame Antwort löst falschen Reset aus"
ist damit ausgeschlossen (der alte Code wartete nur ca. 60 ms und brach beim ersten falschen Index ab; das ist jetzt 300 ms bzw. 1 s und tolerant).
Zähler-Verhalten: Die Antwort trägt den eigenen Zähler des Geräts. Ein frisch geöffnetes Handle sieht den alten, großen Zähler der letzten Sitzung
(`sent 1, got 41825`, harmlos). `sent 7, got 1` ist dagegen die Signatur eines neu gestarteten Gerätezählers (`device::counter_restarted`); eine langsame Antwort
zeigt die vorige Antwort (`got 6`). Nur die Reset-Signatur löst das Neuschreiben aus, jedes andere Abgleichen wird nur protokolliert.
Experimente am echten Gerät: (1) Ein zweiter Prozess, der das Gerät nur öffnet und schließt, stört die laufende Bridge nicht. (2) Ein gleichzeitiger
Befehl aus einem zweiten Prozess führt zu einem USB-STALL (`TSTATUS_USBD_STATUS_STALL_PID`) bei einem der beiden; die Bridge baut danach in ca. 1 s selbst neu auf.
Welcher Fremdzugriff den Zähler in deinem Fall zurücksetzte, ist nicht bewiesen. Verdacht: ein zweiter Zugriff auf das Gerät (anderes Programm oder ein zweiter `goxlr-bridge`-Prozess, z. B. ein Werkzeug mit `--no-lock`
gibt es nur für Entwicklung) oder das Treiber-Panel. Beim nächsten Auftreten schreibt die Bridge den Verlauf der letzten 40 Anfragen und die laufenden GoXLR-/Elgato-Prozesse ins Log.
Mehr als 3 echte Resets in 120 s beenden die Sitzung (Neuaufbau mit Backoff) statt endlos neu zu schreiben.

## D17 Config-Watcher
Entprellt (Änderung muss 300 ms stabil sein), eigene Schreibvorgänge werden am Inhalts-Hash erkannt und ignoriert, ein neu geladener Inhalt, der der
laufenden Konfiguration entspricht, löst weder Neuschreiben noch Log aus. Prüfung alle 250 ms. Getestet: identisches Speichern = stumm, Speichern = 1 Eintrag, zwei Schreibvorgänge von außen = 1 Reload.
Vorherige Ursache der Doppelmeldungen: Die API speicherte die Datei, der Watcher sah die Änderung, bevor die Nachricht den Kern erreichte (zwei Anwendungen derselben Konfiguration).

## D18 Hänger: Watchdog, Panic-Schutz, Logdatei
Beste Erklärung ohne Log: ein Thread war tot (stiller Panic) oder steckte in einem Treiberaufruf. Jetzt: Panic-Hook schreibt jeden Panic ins Log,
die Schleifen von Kern und Adaptern laufen nach einem Panic weiter (`catch_unwind`), Locks überleben einen Panic. Watchdog: Kern, GoXLR- und Wave-Link-Adapter melden
Herzschläge samt Stelle; nach 10/15/30 s Stille Fehlermeldung mit Stelle, nach 30/45/90 s startet sich der Prozess selbst neu (max. 3 mal in Folge, danach Meldung; ein Prozess mit
mehr als 30 min Laufzeit beginnt die Zählung neu). Log: `logs\goxlr-bridge.log` (1 MB, 3 Dateien). Getestet mit künstlichem Hänger (Testschalter `GXB_TEST_STALL`, `GXB_WATCHDOG_FAST`).
Display-Schreiben läuft in Einzelschritten (ein Befehl je Schleifendurchlauf), damit Fader/Tasten nie hinter einem Schwung großer Schreibbefehle warten.

## D19 GoXLR-Effekte neutral
Beim Verbinden, nach jedem echten Reset und bei "Neu schreiben": Robot/Megaphone/HardTune aus, Encoder 1-4 "enabled" = 0 (entkoppelt die Encoder von der DSP),
Pitch/Gender/Megaphone/HardTune-Amount 0, Reverb/Echo-Amount -36 dB (Minimum; 0 wäre voll nass), Encoder-Positionen 0. Schlüssel aus `EffectKey` des Utility.
Gemessen: Die Encoder melden auch danach Positionen (`SetEncoderValue(Gender,5)` liest sich als 5 zurück), Encoder-Actions funktionieren also weiter.
Schalter `device.neutral_effects` (Standard an). Die Effekttasten lösen am Gerät nichts aus, solange die Bridge keine "enabled"-Schlüssel schreibt (tut sie nie).
Vermutung zur zu hohen Stimme: Pitch/Gender-Encoder standen nach meinem Encoder-Test (auf +24 gedreht) im Gerät; das Gain-Rätsel (40 -> 50 = +2 dB) kann ebenfalls dadurch/durch Kompressor-Standardwerte kommen: nach dem Fix neu messen.

## D20 Direct Monitoring
`device.volumes.mic_monitor` (Kanal Mic Monitor, 0..255, Standard 0, wird bei jedem Schreiben explizit gesetzt) und Routing Mikrofon -> Kopfhörer (`device.routing.mic` enthält `headphones`).
Weboberfläche, Seite Gerät: Schalter + Regler + Hinweis zur Doppelung mit dem Wave-Link-Monitor-Mix; Bestätigung beim Speichern, wenn Monitoring lauter wird.

## D21 Git
Git 2.55 per winget installiert (auf Wunsch). Das Repository beginnt mit dem Snapshot `final.zip` (Stand nach dem Nachtlauf), die Änderungen dieser Runde sind eigene Commits.
`.gitignore`: target, node_modules, config.json (Token!), backups, logs, Snapshots. `web\dist` und das gepackte Plugin sind versioniert (werden zum Bauen bzw. Ausliefern gebraucht). Snapshots bleiben als Zusatz.

## D22 Monitoring-Modus (Aufgabe 1)
- **Kein Zugriff auf die Wave-Link-Mute-Taste als Nutzer-Signal im Modus direct:** Die Zelle Mic/Monitor-Mix muss in `direct` stumm sein (sonst hörst du dich doppelt),
  also kann ihr Mute nicht zugleich dein Mute sein. Dein Mute lebt deshalb als `monitoring.user_mute` und wirkt auf das Direkt-Signal (Mic Monitor = 0).
  Auslöser: Slot-Mute am GoXLR / Stream Deck / Web auf dem Mic-Slot, oder ein Klick auf Mute in Wave Link (die Zelle wird "entstummt", die Bridge erkennt das als Nutzer
  und stellt sie sofort wieder stumm). Slot-LED und Status zeigen `user_mute`.
- **Echo-Unterdrückung:** Nach jedem eigenen Stummsetzen gilt 1,2 s lang jedes "entstummt" als altes Echo (kein Nutzer); ist die Zelle danach noch entstummt, wird sie einmal
  still wieder stummgesetzt. Grenze: Ein echter Mute-Klick in den ersten 1,2 s nach dem Umschalten wird ignoriert.
- **Lautstärke:** `Mic Monitor = 255 * Kurve(Pegel) * 10^(trim_db/20)`. Der Wert 255 bei 0 dB Trim entspricht nicht notwendig der Lautstärke von Wave Link: Der Trim ist zum Angleichen da (Anleitung in der Oberfläche).
  Gibt es keine Zelle im Monitor-Mix, gilt Pegel 1,0 und nichts wird stummgesetzt.
- **Routing gehört dem Modus:** `device.routing.mic` bekommt `headphones` genau im Modus direct; die Matrix-Zelle Mic -> Kopfhörer ist in der Oberfläche gesperrt.
- **Neustart/Reset:** Modus, `saved_muted` und `user_mute` stehen in config.json. Beim Start wird das Gerät sofort mit dem Modus geschrieben (`effective_device`), bei der ersten Wave-Link-Matrix wird die Zelle wieder stumm gesetzt. Nach einem GoXLR-Reset schreibt der Adapter den aktuellen Mic-Monitor-Pegel neu (er merkt sich den letzten Wert).
- **Sauberes Beenden (Tray "Beenden"):** Direct wird rückgängig gemacht: Mic im Monitor-Mix auf `saved_muted` (nie stumm ohne Log), GoXLR-Route aus, Eintrag im Log; `mode = direct` bleibt gespeichert. Hartes Beenden (Prozess killen/Absturz) lässt Direct bis zum nächsten Start aktiv (getestet: wird wieder gesetzt).
- **Namen statt Ids:** `mic_channel`/`monitor_mix` sind Wave-Link-Namen (ohne Groß-/Kleinschreibung); beim ersten Kontakt vorbelegt. Dein Mikrofon heißt in Wave Link inzwischen "Mic".
- **Gefundener Fehler nebenbei:** Die Log-Kurve der Weboberfläche war das Gegenteil der Bridge (log1p statt Audio-Taper). Angeglichen und getestet.

## D23 Stream-Deck-Plugin aufgeräumt (Aufgabe 2)
Das offizielle Wave-Link-Plugin (3.4.0) bietet: Wave Control (Wave-Gerät stumm/Gain), Audio Effect, Channel Level (Pegel/Mute je Kanal, Taste und Dial), Add to Channel,
Channel Audio Effect, Mix Level, Mix Output Device, Output Control, Main Output Device, Soundboard (Quelle: lokalisierte Aktionsnamen in `...\com.elgato.wave-link.sdPlugin\en.json`;
das Manifest ist von Elgato verschlüsselt). Dubletten entfernt: "Slot stumm" und "Beliebige Action" (Letzteres ist per Weboberfläche und GoXLR-Tasten möglich).
Unser Plugin enthält nur noch, was das offizielle nicht kann: Fadergruppe wählen, Nächste/Vorherige Gruppe, Ansicht umschalten (gedimmt ohne `alt`), Monitoring-Modus (Taste zeigt den aktiven
Modus), Bridge-Status (Verbindungen, Druck öffnet die Weboberfläche). Der Dial "Slot Pegel" bleibt als Ausnahme: Er folgt dem aktiven Gruppen-Slot und ist daher kein Duplikat zum Channel-Level-Dial.

## D24 Fader-LEDs: was die Hardware kann (Aufgabe 3a/3b)
Aus dem goxlr-utility: Anzeigestil `FaderDisplayStyle` = TwoColour, Gradient, Meter, GradientMeter, gesendet als zwei Bytes (gradient, meter) = (0,0), (1,0), (0,1), (1,1) per `SetFaderDisplayMode`
(das Utility kommentiert den Befehl mit "Seemingly broken?"; am Gerät nahm er ihn fehlerfrei an, ob er sichtbar wirkt, kann nur der Nutzer sehen).
Farben: nur ZWEI je Fader (Colour 0/1); die 12 zusätzlichen Einträge der Farbkarte ab Firmware 1.3.40 beschreibt das Utility nie. Die Bridge schreibt wie das Utility nur Eintrag 0 und 1 (vorher füllte ich alle 14 mit einer Farbe).
Folgerungen: (1) Mehrstufige Verläufe, einzelne LEDs und ein frei setzbarer Balken sind nicht möglich. (2) Die Leiste zeigt in Gradient/TwoColour von selbst die Faderposition (Kanal-Lautstärke), auch bei Motorfahrt: nichts zu tun.
(3) Der "Meter"-Stil zeigt den Pegel, den das GoXLR selbst misst (Fader-Kanäle ohne Audio zeigen nichts).
Umsetzung: `static` = die beiden Endfarben, die Hardware rechnet den Verlauf; `relative` = die Bridge rechnet aus einem Wert die Farbe über alle Stützpunkte, schreibt Farbe 1 = Farbe 2 (auf Sechzehntel gerundet, höchstens ca. 8 Schreibvorgänge/s).
Annahme (nicht verifiziert): Farbe 1 = unten, Farbe 2 = oben. Falls die Leiste andersherum aussieht: `display.fader_led_swap`.

## D25 Echte Pegel als Farbe (Aufgabe 3c)
`levelMeterChanged` ist abonnierbar, wenn man die Form des offiziellen Plugins nutzt: `{"levelMeterChanged":{"id":"<konkrete Id>","subId":"<Mix-Id, nur bei Kanal im Mix>","isEnabled":true,"type":"channel|mix|input|output"}}`
(ich hatte vorher `id:"all"` versucht, das lehnt Wave Link ab). Nachrichten: `{"channels":[{"id","subId?","levelLeftPercentage","levelRightPercentage"}]}`, Werte 0..1, nur bei Änderung.
Die Hardware kann die Balkenlänge aber nicht frei setzen, daher gibt es keine echte Pegelanzeige als Balken. Umgesetzt ist "Pegel als Farbe" (`source: level`): Die Balkenlänge bleibt die Faderposition, die Farbe folgt dem Wave-Link-Peak.
Die Bridge abonniert nur die Meter, die ein Level-LED der aktiven Gruppe braucht (und kündigt sie bei Gruppenwechsel). Verifiziert: Abo mit `subId` wird angenommen; Pegel unter Signal habe ich nicht gesehen (nichts gespielt, nicht gesprochen).
Der Gerätetest-Befehl: `POST /api/led/test` (12 s, optional mit Motorfahrt).

## D26 Pegelsimulation: erst Machbarkeit, dann Bau (Runde 3)
- Gebaut ist nur, was für den Machbarkeitstest und die Sicherheit nötig ist (WASAPI-Player, Sicherheitsregeln, Testablauf, Messbefehle). Die eigentliche Funktion (Schalter in der Weboberfläche, Pegelverfolgung im Betrieb) folgt nach den Beobachtungen zu Frage 1 und 2, weil Frage 2 die Auslegung bestimmt (Fader-Gewinn kompensieren oder nicht).
- Ich habe den LED-Teil nicht selbst "laufen lassen": Er braucht jemanden vor dem Gerät, und die Vorgabe war, vorher die Kopfhörer abnehmen zu lassen. Den technischen Probelauf mit höchstens -40 dBFS konnte ich nicht machen, weil bei dir bereits eine Bridge lief (ich habe sie nicht angefasst).
- Befund Windows-Standardgerät: `Chat (… GoXLR)` ist Standard. Die Bridge ändert diese Einstellung nie; der Test verweigert sich, bis sie geändert ist.
- Die API liefert für unbekannte `/api/*`-Pfade jetzt 404 statt der HTML-Seite (aufgefallen, als der neue Endpunkt gegen eine ältere Bridge lief).
- `levelsim-test` hat ein Zeitfenster von 8 s vor dem Start (Kopfhörer abnehmen) und läuft in der laufenden Bridge, weil nur sie das Gerät besitzt; während des Tests ist die Wave-Link-Kopplung der Fader angehalten (`hold`), Handbewegungen erreichen Wave Link nicht.


## D27 Weboberfläche optional im Heimnetz (Runde 3)

- **Eigener Listener je privater IPv4**, eigener Port (`network.port`, 47801), nie `0.0.0.0`; der lokale Listener bleibt unverändert. So kann die Netz-Seite nicht versehentlich die lokalen Token-Regeln erben.
- **Default-Deny** (`netsec::classify`): neue Endpunkte sind aus dem Netz gesperrt, bis sie ausdrücklich freigegeben werden. Hardware-Experimente, Backups, Autostart, Stream-Deck-Token und alle `/api/network*` sind **nur lokal**, auch für Administratoren.
- **Passwort** Argon2id (Standardparameter), mindestens 10 Zeichen; zwei Rollen mit verschiedenen Passwörtern. Hashes lassen sich nur über die Passwort-Endpunkte setzen; `PUT /api/config` übernimmt `network` nie aus dem Upload; Config-GET/Export maskieren sie.
- **Sitzungen** nur im Speicher (Neustart = alle abgemeldet), 256-Bit-ID, getrenntes CSRF-Token, Leerlauf-Ablauf `session_hours`, absolut 7 Tage. Cookie HttpOnly + SameSite=Strict. **Kein `Secure`-Flag, kein TLS**: ein selbstsigniertes Zertifikat würde auf dem Handy nur Warnungen erzeugen und Nutzer ans Wegklicken gewöhnen. Die UI sagt deutlich: reines HTTP, nur im vertrauenswürdigen Heimnetz; von außen nur per VPN.
- **Sperre** 5 Fehlversuche/10 min je IP → 15 min; 40 insgesamt → 5 min global. Gegen verteilte Versuche und gegen das Ausspähen der Rolle (beide Hashes werden stets geprüft, 400 ms Verzögerung bei Fehlern).
- **CSRF**: Host-Prüfung, `Origin == http://<Host>` für schreibende Anfragen und WebSocket, zusätzlich `X-CSRF-Token`. Das Stream-Deck-Token gilt nur lokal.
- **Windows-Firewall** wird nie angefasst; die UI zeigt den PowerShell-Befehl (Profil „Privat“, dieser Port, diese .exe) zum Ausführen als Administrator, ebenso den Befehl zum Entfernen.
- **mDNS** (`mdns-sd`) optional, nur solange der Zugriff an ist; Name `<mdns_name>.local`, wird in die Host-Liste aufgenommen.
- **Entwicklungshilfe** `serve-only --config <Datei>`: nur API/UI/Netz ohne Gerät, eigener Ordner und Ports; so ließ sich alles live prüfen, ohne die laufende Bridge zu stören (`tools\lantest.ps1`).
- Bekannte Grenze: die Reihenfolge „erst nach dem Pegel-Test“ wurde so gelesen, dass die Test-Infrastruktur (Phase A) fertig ist; Phase B (Pegelfolge-Funktion) wartet auf die Beobachtungen und ist unberührt.

## D28 Pegelanzeige über Ersatzsignal: gebaut (Runde 4)

- **Beobachtung** (Gerät, Firmware 1.4.3): nur der Stil `gradient_meter` zeigt einen springenden Balken, `meter` färbt die ganze Leiste; gemessen wird **nach dem Fader**. Daher keine Fader-Korrektur in der Amplitude, Vorlagen „Aussteuerung“ im Stil `gradient_meter` (Grün/Rot statisch, oder einfarbig, weil der Nutzer am Ende eher einen einfarbigen Ausschlag möchte).
- **Audio im Hilfsprozess**: WASAPI aus dem Bridge-Prozess hing (Treiber-DLL im selben Prozess). Ein Kindprozess (`audio-helper`) mit stdin/stdout-Protokoll trennt Ton und Gerätesteuerung; endet die Bridge, schließt stdin und der Ton endet mit. Kein zusätzlicher Dienst, kein offener Port.
- **Amplitude** = Wave-Link-dB, verschoben so, dass 0 dBFS in Wave Link auf -14 dBFS (getestete Obergrenze) landet. Hart begrenzt bleibt es bei 0,25 im Player.
- **Quellenwechsel**: 150 ms Stille, Meterwerte nicht mehr abonnierter Ziele werden verworfen, damit nach einem Gruppenwechsel nie der alte Pegel stehen bleibt.
- **Sicherheit** unverändert streng: Start erst nach bestandener Prüfung, Verstoß = sofort Stille + Warnung (Log, Übersicht), automatisch weiter, wenn alles wieder passt; nach GoXLR-Reset erst nach erneutem Schreiben der Gerätekonfiguration. Einschalten wird abgelehnt, solange einer der vier Kanäle geroutet ist.
- **Vorschau** in der Oberfläche ist eine Näherung (Wave-Link-Meter × Faderposition); maßgeblich ist das Gerät.

## D29 Feste Belegung, Line In / Console / Line Out (Runde 4, Teil B)

- **Routing wird abgeleitet, nicht editiert.** `device.io` ist die einzige Quelle; `belegung::routing(io)` erzeugt das Routing, `expand` füllt Routing, io-Pegel und Fader. Ein von Hand eingetragenes `device.routing`/`device.faders`, das abweicht, wird mit Erwartet/Gefunden-Meldung abgelehnt (Anforderung „prüft und lehnt Abweichungen ab“). Grund: Die Belegung soll nicht aus Versehen kippen; die freie Routing-Matrix der Gerät-Seite entfällt.
- **Rückkopplungsregel** als eigene Prüfung (`feedback_violations`): nichts aus `system/game/chat/music/sample` auf `chat_mic/broadcast/sampler`. Line In und Console dürfen dorthin (Hardware-Eingänge).
- **Line Out** nur „aus“ oder „Kopie des Kopfhörers“: Kopie heißt, jedes Signal, das auf den Kopfhörer geht (System, direkt abgehörte Eingänge, optional Mic im Modus Direct), geht auch auf Line Out; eigener Pegel, startet bei 0.
- **Direkt abhören** von Line In/Console = zusätzliches Routing auf den Kopfhörer; die Oberfläche warnt, wenn derselbe Eingang („Broadcast Stream Mix“ bzw. „Sampler“) in Wave Link im Monitor-Mix hörbar ist (Doppelhören).
- **Pegelsprünge**: Einschalten oder Erhöhen um mehr als 24 Schritte muss beim Speichern bestätigt werden (wie Kopfhörer/Gain).
- **Schema 2** mit Migration; die bisherige Konfiguration des Nutzers ergibt keine Änderung am Gerät (Line In/Console aus, Line Out aus).
- Weitere Ausgänge mit eigenen Mixen laufen über andere Geräte am PC direkt in Wave Link; der GoXLR bekommt keinen zusätzlichen Wave-Link-Mix (Entscheidung des Nutzers).


## D30 Farbreihenfolge, Ausschlag der Pegelanzeige, Autostart ohne Fenster (Runde 5)

- **Farben**: Am Gerät liegt der erste Farbplatz eines Faders oben (Beobachtung des Nutzers: Grün oben, Rot unten bei „unten Grün“). Korrigiert an genau einer Stelle, beim Schreiben der Farbtabelle (`led.rs`): `colour_one` (unten) geht auf Platz +1, `colour_two` (oben) auf +0. Konfiguration, Snapshot und Vorschau behalten die Bedeutung unten/oben, deshalb entspricht die Vorschau dem Gerät ohne weitere Änderung; `fader_led_swap` bleibt für Sonderfälle.
- **Ausschlag** als Teil der LED-Einstellung (`FaderLed.meter`), damit die bestehende Vererbung Standard → Gruppe → Slot und „Am Gerät testen“ ohne Sonderweg gelten. Empfindlichkeit wirkt vor der Begrenzung: die Füllung wird bei 1 abgeschnitten, die Amplitude ist damit nie größer als bei voller Leiste. Ansprechverhalten (Release, Spitzenhaltung) rechnet die Engine selbst; fallende Werte gehen höchstens alle 25 ms an den Hilfsprozess. Vorlagen behalten beim Anwenden den eingestellten Ausschlag.
- **Autostart**: Der Eintrag unter HKCU\…\Run startet `"<exe>" run`. Weil das Programm ein Konsolenprogramm ist (die CLI-Befehle schreiben auf die Konsole), hätte Windows dabei ein Fenster geöffnet. `run` gibt jetzt eine eigene, nur für sich geöffnete Konsole sofort frei (kurzes Aufblitzen möglich); aus einem Terminal gestartet bleibt sie. Der Autostart bleibt aus, bis der Nutzer ihn in der Oberfläche einschaltet.


## D31 Ziel-Aktionen und Mikrofon-Stumm nach GoXLR-Vorbild (Runde 6, Teil 1)

- **Zeile = Kanal-Master, Spalte = Mix-Master.** Wave Link 3 hat für jeden Kanal und jeden Mix einen eigenen Pegel und ein eigenes Stumm (die Matrix der Bridge liest beides, `setChannel`/`setMix` ohne `mixes` schreiben es). Eine Zeile schaltet daher nicht n Zellen, sondern den Master; die Zellen bleiben, wie der Nutzer sie gesetzt hat.
- **Gemischter Zustand:** Zeile: Master stumm = stumm; Master an, aber in einzelnen Mixen stumm = „teilweise“. Spalte: nur der Mix-Master zählt (fast jeder Mix hat einzelne stumme Kanäle, sonst wäre die Taste dauernd orange). Zielgruppe: alle = stumm, keine = laut, sonst teilweise. **Umschalten aus „teilweise“ schaltet stumm** (sicherer Fall beim Mikrofon). Anzeige: rot = stumm, orange = teilweise, blinkend = überall stumm durch langes Drücken (siehe Beleg unten).
- **Bridge-Mute vs. Nutzer-Mute:** Alle Stumm-Aktionen laufen über dieselbe Prüfung wie die Slot-Mutes (`slot_muted`): Die Zelle Mikrofon × Monitor-Mix ist im Modus Direct das Stumm der Bridge; eine Aktion darauf wirkt als Nutzer-Stumm des Direkt-Signals. Das Direkt-Signal wird beim Stummschalten des ganzen Mikrofon-Kanals standardmäßig mitgeschaltet (`direct_monitor`), und nur ein Stumm, das die Ziel-Aktion selbst gesetzt hat, hebt sie auch wieder auf.
- **GoXLR-Vorbild, gegen den Quellcode geprüft.** Quelle: `goxlr-utility` (MIT), Commit `49ab4e434f1d88c1b6005926a5734070cf8a709b` vom 2026-09-18; Pfade relativ zum Repository. Die frühere Fassung dieses Punkts stammte aus dem Gedächtnis; Haltezeit, Standardverhalten und Blinken wichen ab.

  | Verhalten im Utility | Beleg | Bridge (Vorlage) |
  |---|---|---|
  | Cough-Standard: **Halten**, Ziel **All**. `Default.goxlr` setzt beides nicht | `profile/src/components/mute_chat.rs:66-67`, `defaults/resources/profiles/Default.goxlr` (`profile.xml`, `<muteChat>`) | **angeglichen**: Vorlage-Standard war Umschalten, ist jetzt Halten; Umschalten bleibt wählbar |
  | Halten: stumm beim Drücken, frei beim Loslassen; langes Drücken bewirkt nichts | `daemon/src/device.rs:864-884`, `886-890`, `946-957` | stimmt (`hold`) |
  | Umschalten: wirkt erst beim Loslassen; nach langem Drücken bewirkt das Loslassen nichts | `daemon/src/device.rs:865-868`, `907-911` | stimmt (`long_press_all`) |
  | Haltezeit Standard **500 ms**, einstellbar; Auslösung noch während des Haltens | `daemon/src/settings.rs:429`, `834`; `daemon/src/device.rs:503-514`; `ipc/src/lib.rs:304` | **angeglichen**: war 1 s, jetzt fest 500 ms; nicht einstellbar |
  | Langes Drücken (Umschalten): Taste an, Blinken an, ganzer Kanal stumm, auch Mithören | `daemon/src/device.rs:892-903`, `3324-3331` | Kanal-Master stumm, Direkt-Signal mit (`direct_monitor`) |
  | Ein kurzer Druck beendet jeden Stumm-Zustand: Taste und Blinken aus, Teil-Stumm ebenfalls | `daemon/src/device.rs:913-928` | **angeglichen**: nach kurz → lang → kurz blieb die Zelle stumm; jetzt beides frei |
  | Stumm-Ziele: All, ToStream, ToVoiceChat, ToPhones, ToLineOut, ToStream2, ToStreams; Teil-Stumm trennt nur diesen Weg, Kopfhörer bleiben außer bei ToPhones | `profile/src/components/mute.rs:181`; `daemon/src/device.rs:3335-3363` | Zeile = All, Zelle = ein Ausgang, Zielgruppe = mehrere; Zelle Mikrofon × Monitor-Mix im Modus Direct entspricht ToPhones |
  | LEDs: blinkend = überall stumm, Farbe 1 = stumm, sonst Aus-Stil (Standard gedimmt); Blinken ist Zustand `0x03` | `daemon/src/profile.rs:1088-1108`, `2524-2545`; `usb/src/buttonstate.rs:7-11`; `daemon/src/profile.rs:997-998`, `1057-1058` | **angeglichen**: Blinken ergänzt (`led.rs`) und nur noch bei langem Drücken |
  | Fader-Mute kurz: wirkt beim Loslassen; bei Funktion All (Standard): Kanal stumm, **Fader fährt auf 0**, Position gemerkt, leuchtet dauerhaft | `daemon/src/device.rs:632-655`, `817-823`, `995-1049`; `profile/src/components/mute.rs:57` | **angeglichen** bei `slot.mute.toggle` auf GoXLR-Tasten: wirkt beim Loslassen. Der Fader bleibt stehen (Entscheidung des Nutzers) |
  | Fader-Mute lang: Blinken, bei Funktion ToX Wechsel auf All; lang bei „überall“ bewirkt nichts; nächster kurzer Druck hebt auf und stellt die Position wieder her | `daemon/src/device.rs:601-615`, `817-822`, `1039-1041`, `826-828`, `1078-1092` | **angeglichen**: 0,5 s = Kanal-Master stumm, Blinken, ein kurzer Druck hebt alles auf. Der Fader bleibt stehen, also nichts zum Wiederherstellen. Ein Slot auf einem ganzen Mix schaltet den Mix stumm und blinkt nicht, weil es kein „überall“ darüber gibt |

  Bewusste Abweichungen, jede begründet:
  - **Stumm in Wave Link, nicht am Gerät.** Das Utility schaltet den Kanal und den Mikrofon-Eingang am GoXLR (`daemon/src/device.rs:875-876`, `3327-3330`). Die Bridge schaltet nur Wave Link. **Ein Programm, das das GoXLR-Gerät „Chat Mic“ direkt statt über Wave Link aufnimmt, hört das Mikrofon also weiter.** Grund: Der Auftrag lautet, Wave Link zu steuern. Wer das nicht will, schaltet `monitoring.device_mute_on_all` ein.
  - **Getrennte Stumm-Quellen.** Cough und Fader-Mute führen eigene Zustände und heben sich nicht gegenseitig auf (`daemon/src/device.rs:917-918`, `947`, `1082-1083`, `1621-1638`). Die Bridge liest den Zustand aus Wave Link, weil die LED auch Änderungen von anderswo zeigen soll; ein Druck aus „stumm“ hebt das Stumm also auf, egal wer es gesetzt hat.
  - **Farben:** Rot für stumm ist vom Nutzer vorgegeben, Orange für „teilweise“ ist eine Entscheidung der Bridge; im Utility kommen die Farben aus dem Profil, und „teilweise“ gibt es dort nicht.
  - **Keine Sprachansagen** (TTS, `daemon/src/device.rs:879-880`).
  - **API und Stream Deck:** `slot.mute.toggle` von dort schaltet weiter sofort um; nur GoXLR-Tasten haben ein Loslassen.
  - **Stumm am GoXLR ist abschaltbar ergänzt** (`monitoring.device_mute_on_all`, Standard aus, siehe nächster Punkt).

  Nicht aus dem Quellcode ableitbar: wie das Blinken am Gerät aussieht (die Firmware macht das, die Bridge schreibt Farbe 2 der Tasten schwarz). Am Gerät prüfen, siehe `MORGEN.md`.
- **Stumm auch am GoXLR (Option, Standard aus).** Der Mic-Kanal am Gerät folgt dem Wave-Link-Master des Mikrofons: Kanal aus `monitoring.mic_channel` und der Kanal, den die Cough-Taste stummschaltet (beim Nutzer ist das ein anderer, „Mikrofon (Voicemod)“). Geschrieben wie im Utility: `SetChannelState` plus Effekt `MicInputMute` (`daemon/src/device.rs:875-876`, `daemon/src/mic_profile.rs:762-785`, `types/src/lib.rs:260`).
  - **Abgeleitet statt gemerkt:** Der Soll-Zustand wird bei jedem Tick aus Wave Link berechnet. So bleibt das Mikrofon nie am Gerät stumm, wenn das Stumm woanders aufgehoben wurde. Auch ein Master-Stumm aus der Wave-Link-Oberfläche wirkt deshalb.
  - **Nicht ohne Master:** Ein Stumm nur in einem Mix schaltet das Gerät nicht. Ist Wave Link weg, bleibt der letzte Zustand, weil der Master dann unbekannt ist.
  - **Neu schreiben:** Das Schreiben der Konfiguration hebt jedes Stumm auf (`setup.rs`), der Adapter setzt es danach wieder. Beim Beenden wird es aufgehoben; nach einem Absturz hebt es der nächste Start auf.
  - **Direct Monitoring:** Dasselbe Signal, also ist bei stummem Mic-Kanal auch das Direkt-Signal still, auch wenn eine Aktion `direct_monitor: false` hat. Das Stumm der Bridge (`user_mute`) bleibt davon getrennt und wird nicht verändert.
- **Namen statt IDs**, damit Belegungen nach einem Wave-Link-Neustart oder Geräte-Tausch weiter passen; nicht gefundene Namen werden gemeldet und ändern nichts.


## D32 Abdunkeln bei Standby und Herunterfahren (Runde 6, Teil 2)

- **Empfang im Tray-Fenster** (verstecktes Top-Level-Fenster): `WM_POWERBROADCAST` (`PBT_APMSUSPEND`, `PBT_APMRESUMEAUTOMATIC`, `PBT_POWERSETTINGCHANGE` mit `GUID_CONSOLE_DISPLAY_STATE`), `WM_QUERYENDSESSION`/`WM_ENDSESSION`, `WM_WTSSESSION_CHANGE` (nach `WTSRegisterSessionNotification`). `PBT_APMRESUMESUSPEND` wird ignoriert, weil `PBT_APMRESUMEAUTOMATIC` bei jedem Aufwachen kommt (sonst doppelt neu schreiben).
- **„Synchron, ohne auf andere Threads zu warten“**: Den Treiber-Handle des GoXLR besitzt allein der GoXLR-Thread (das Treiber-DLL ist nicht für gleichzeitige Zugriffe gemacht). Deshalb geht die Anforderung über `PowerGate` (Atomics + Condvar) direkt an ihn; er prüft sie am Anfang jeder Runde (alle 15 ms) vor allem anderen. Gewartet wird nur auf diese Bestätigung und höchstens 1,5 s (Windows lässt beim Standby etwa 2 s); auf Kern, Wave Link oder Web wird nicht gewartet. Die Dauer steht im Log. Ist kein GoXLR verbunden, wird gar nicht gewartet.
- **Herunterfahren**: Abdunkeln schon bei `WM_QUERYENDSESSION` (da ist noch Zeit), bei `WM_ENDSESSION` danach höchstens 1,5 s Aufräumen des Monitoring-Modus. Das Herunterfahren wird nie verzögert oder verhindert.
- **Zustandsautomat** (`PowerState`, rein und getestet): dunkel, solange ein Grund besteht (Standby/Shutdown mit Schalter 1, Sperre/Bildschirm aus mit Schalter 2). Gesperrt aufwachen bleibt dunkel bis zum Entsperren.
- **Watchdog**: Standby wird nicht mehr als Hänger gewertet (siehe Commit „Watchdog: Standby nicht als Hänger werten“, beobachtet am 29.10.).
- Ersatzsignal: Der Runner der Pegelanzeige gilt als „aus“, solange es dunkel ist (Hilfsprozess beendet, Stille).
- Fader auf 0 (Wunsch des Nutzers, `display.dark_faders_down`, Standard an): nach LEDs und Scribbles fährt der GoXLR-Thread die vier Fader-Kanäle auf 0 und merkt sich die Positionen. Unbedenklich, weil Game/Chat/Music/Sample laut Belegung nirgendwohin geroutet sind. Solange es dunkel ist und 1,2 s nach dem Hin- und Rückweg werden Faderwerte nicht als Handbewegung gemeldet (Wave Link bleibt unverändert); Motorbefehle der Engine im Dunkeln aktualisieren nur die gemerkte Position. Beim Aufwachen fahren die Fader zurück, danach gleicht der Matrix-Abgleich der Wave-Link-Neuverbindung ohnehin alles ab.


## D33 Stream Deck: Aktion „Ziel steuern“ (Runde 6, Teil 3)

- Eine Aktion für Taste und Stream-Deck-+-Dial; Einstellungen im Property Inspector (Ziel Zelle/Zeile/Spalte, Kanal- und Mix-Liste live aus `GET /api/matrix` über das Plugin, Operation, Werte in %).
- Der Zustand (stumm/teilweise/laut, Pegel) kommt von der Bridge (`POST /api/target/state`), nicht aus eigener Rechnung im Plugin: so gilt dieselbe Regel wie für die GoXLR-Tasten (Kanal-Master, Bridge-Mute der Monitor-Zelle). Abfrage gebündelt für alle sichtbaren Tasten, höchstens alle 250 ms, angestoßen durch die Zustandsmeldungen der Bridge.
- Halten und langes Drücken senden `phase: down/up`; die Zeitmessung (1 s) macht die Bridge, nicht das Plugin.
- Dial: Drehen = relativ je Rastung (Schritt in %), Drücken = stumm umschalten.
- Vorlage „Mikrofon stumm“ setzt Zeile = Mikrofon-Kanal der Bridge, umschalten, langes Drücken = überall stumm.
- Nicht gedoppelt: einzelne Kanal-/Mix-Regler, Gerätewahl, Effekte usw. bleiben beim offiziellen Wave-Link-Plugin.


## D34 Farben aller Tasten und Leuchtelemente

Quelle: goxlr-utility, Commit `49ab4e4` (Pfade relativ zum Repository).

- **Was die Farbkarte kennt** (`usb/src/colouring.rs:9-62`, Anzahl `:65-77`, Lage `:122-164`): 24 Tasten mit je 2 Farben, 4 Fader-Leisten (2), 4 Scribbles (1), 4 Encoder (3, Reihenfolge aktiv +0, inaktiv +1, Knopf +2; `:179-226`, Bedeutung `client/src/cli.rs:613-620`), Logo „Accent“ und Innenbeleuchtung aus einer Farbe (`daemon/src/profile.rs:2913-2914`). „Global“ gibt es am Gerät nicht, es ist im Utility nur eine Hülle für alle Farben (`daemon/src/profile.rs:658-660`, `1933-1936`). Die Bridge bildet das als Farbschema ab.
- **Zustände einer Taste** (`usb/src/buttonstate.rs:6-12`): Farbe 1, Farbe 2, Farbe 1 gedimmt, Farbe 2 gedimmt, blinkend. Aus-Stile im Utility: gedimmt, Farbe 2, Farbe 2 gedimmt (`types/src/lib.rs:499-503`).
- **Bedienung statt Geräte-Zustände:** Einstellbar sind Farbe „an“, Farbe „aus“, Aus-Stil (gedimmt, hell, dunkel), „teilweise“ und die zweite Blinkfarbe. Die Bridge schreibt wie bisher die jeweils aktuelle Farbe auf Farbe 1 und nutzt nur die am Gerät schon bewährten Zustände Farbe 1, Farbe 1 gedimmt und blinkend. Der Zustand „Farbe 2 gedimmt“ wäre sparsamer (kein Schreiben der Farbkarte beim Umschalten), ist am Gerät aber ungeprüft; das Aussehen deiner Tasten soll sich nicht ändern.
- **Vorgaben:** Element schlägt Belegung schlägt Schema; das Schema ist mit den bisherigen Farben vorbelegt, ohne Einstellung ändert sich also nichts. Gruppen- und Slotfarben bleiben Standard ihrer Tasten.
- **Funktion und Farbe getrennt:** Wann eine Taste an ist, entscheidet ihre Belegung (`Engine::leds`); die Einstellungen ändern nur Farben. Tasten ohne Belegung: dunkel oder feste Farbe.
- **Fader-Leisten** bleiben im Designer unter „Licht & Anzeige“ (je Slot, Gruppe, global, mit Live-Quelle); das Schema verlinkt dorthin, damit es keine zweite Stelle dafür gibt.
- **Gerätetest:** `POST /api/lighting/test` zeigt den Entwurf höchstens 30 s, optional mit erzwungenem Zustand aller Tasten (an, aus, blinkend), speichert nichts und endet von selbst.
- **Nicht aus dem Quellcode ableitbar:** wie das Blinken mit zwei Farben am Gerät aussieht und welcher Teil des Encoder-Rings bei Stellung 0 „aktiv“ zeigt. Am Gerät prüfen.
- **Vorschau:** rechnet im Browser nach denselben Regeln (`web/src/lighting.ts`, getestet). Die Leuchtstärke „gedimmt“ ist dort nur angenähert.


## D35 Tests am Gerät jederzeit, auch im Spiel

Entscheidung des Nutzers, ersetzt die Wartelogik: Neustarts der Bridge, kurze Motorfahrten und Schreibtests sind jederzeit erlaubt, auch wenn er spielt oder streamt. Vorher kurz Bescheid geben, nicht auf Antwort warten, nicht auf das Ende von Spielen warten, keine Wächter-Prozesse. Der Ausgangszustand wird danach wiederhergestellt. Unverändert: Standby, Ruhezustand, Abmelden, Neustart und Herunterfahren löst Claude nie selbst aus.

## D36 Fader-Kanäle beim erneuten Schreiben nicht anfassen

Fehler (reproduziert 2026-11-07): Das Nachschreiben der Konfiguration 5 s nach dem Verbinden (`bccb4f5`) setzte auch die Lautstärke der Fader-Kanäle. Das ist die Motorposition: Der Fader fuhr auf 255, die Engine hielt das für eine Hand und schickte es an Wave Link (Game von 40 auf 100 %). Bei einem Start kurz davor trat es nicht auf, die Ursache dieses Unterschieds ist nicht geklärt.

Regel: Läuft die Bridge, schreibt `setup::reapply` alles außer den Lautstärken der Fader-Kanäle (Nachschreiben, `device.reapply`, Änderungen der Gerätekonfiguration). Nur beim Verbinden und nach einem Reset, wenn das Gerät nichts mehr weiß, schreibt `setup::apply` auch sie; danach fährt die Engine die Fader mit Motorfenster auf ihre Pegel. Geprüft über zwei Neustarts: Der Pegel blieb bei 40,4 %.

## D37 Smart App Control beim Einspielen

Auf dem PC ist Smart App Control aktiv, die Bridge ist unsigniert. Am 2026-11-07 wurde eine frisch gebaute Datei zweimal blockiert (Code Integrity 3033/3077, Policy `0283ac0f-fff1-49ae-ada1-8a933130cad6`); erneutes Binden aus demselben Stand lief, drei weitere Bauten ebenfalls. Warum, ist nicht bekannt. Claude schaltet die Richtlinie nicht ab und umgeht sie nicht, das entscheidet der Nutzer.

Einspielen deshalb so: alte Datei umbenennen, bauen, Bridge tauschen, und die alte Datei erst löschen, wenn die neue läuft; sonst die alte wieder starten. So läuft die Bridge während des Bauens weiter.

## D38 GitHub und Installer

Vorbereitet für ein GitHub-Repository: persönliche Pfade und die LAN-IP aus den Dateien entfernt (`MORGEN.md` nennt `<Projektordner>`, `tools/lantest.ps1` nimmt die IP als Parameter), `LICENSE` (MIT) und `THIRD_PARTY.md` (goxlr-utility nur als Referenz, sdpi-components, Marken). Geheimes bleibt per `.gitignore` draußen: `config.json` (API-Token, Passwort-Hashes), `backups/`, `logs/`, `.snapshots/`. Die E-Mail-Adresse in den bisherigen Commits ist unverändert; ein Umschreiben der Historie nur auf ausdrücklichen Wunsch.

Installer mit Inno Setup 6 (`installer/`): nur für den Benutzer, ohne Admin-Rechte, nach `%LOCALAPPDATA%\Programs\GoXLR Bridge`. Er beendet eine laufende Bridge wie das Tray-Menü (WM_COMMAND „Beenden“ an `GoxlrBridgeTray`, erst danach taskkill), legt optional denselben Autostart-Eintrag an wie die Weboberfläche und lässt Konfiguration, Backups und Logs bei Update und Deinstallation stehen. Kein Treiber, keine Firewall-Regel. Gebaut wird in einem eigenen Zielordner (`target/installer`), damit eine laufende Bridge nicht stört. CI (`.github/workflows/ci.yml`) testet jeden Push; ein Tag `v*` baut das Setup und legt einen Release-Entwurf an.

Setup und exe sind unsigniert: SmartScreen fragt nach, Smart App Control kann sie blockieren (D37). Für die eigene Installation des Nutzers bleibt der Projektordner maßgeblich.

## D39 Update-Benachrichtigung

Die Bridge fragt einmal am Tag (erstmals 90 s nach dem Start, nach einem Fehler alle 3 h) `https://api.github.com/repos/Igiderbree/goxlr-bridge/releases/latest` ab, über WinHTTP mit Systemproxy und Windows-Zertifikaten, ohne neue Abhängigkeit. Gesendet wird nur die Anfrage mit `User-Agent: goxlr-bridge/<version>`, keine Daten über Nutzer oder Gerät. Das Repository kommt aus `repository` in `Cargo.toml`; leer heißt keine Prüfung.

Nichts wird heruntergeladen oder installiert. Eine neuere veröffentlichte Version (Entwürfe und private Repositories zählen nicht) meldet die Bridge einmal als Windows-Benachrichtigung (gemerkt in `updates.notified`), im Tray-Menü, als Hinweis in der lokalen Weboberfläche (ausblendbar bis zur nächsten Version) und auf der Seite System. Abschaltbar dort (`updates.check`, Standard an). `/api/update` ist nur lokal; ein Konfigurations-Upload ändert `updates` nicht. Geöffnet werden nur Adressen auf `https://github.com/`.
