# MORGEN

## Pegelsimulation: Machbarkeitstest (Runde 3), bitte ausführen

Gemessen habe ich schon (siehe ARCHITEKTUR "Pegelsimulation"): Wave-Link-Meter laufen über 60 dB (-60 dB = 0, 0 dBFS = 1) und senden bis zu **20 Nachrichten/s**; WASAPI-Ausgabe aus der Bridge funktioniert.
Offen sind zwei Beobachtungen an den LED-Leisten. Vorbereitung:

1. **Windows-Standardgerät ändern.** Bei dir ist `Chat (2- TC-HELICON GoXLR)` Standardgerät (Einstellungen > System > Sound > Ausgabe). Bitte auf ein anderes Gerät stellen (z. B. `System (… GoXLR)` bzw. dein übliches). `goxlr-bridge levelsim-check` muss "Standardgerät-Treffer: keine" melden.
2. **Neue Version bauen und starten** (die laufende Bridge kennt den Test noch nicht): Tray, rechter Klick, Beenden; `cd <Projektordner>; cargo build --release; target\release\goxlr-bridge.exe run`.
3. **Kopfhörer abnehmen** (die Kanäle sind nirgendwohin geroutet und der Ton ist ein leiser 60-Hz-Sinus; die Bridge prüft das, aber sicher ist sicher).
4. `<Projektordner>\target\release\goxlr-bridge.exe levelsim-check` (lesend), dann
   `... levelsim-test meter` und danach `... levelsim-test gradient_meter` (je ca. 45 s; 8 s Vorlauf; Strg+C bricht den Befehl ab, die Bridge räumt selbst auf).
   Nur zum Anschauen mit minimalem Pegel: `... levelsim-test meter --max 0.01`.
5. **Beobachten und mir schreiben:**
   - Frage 1: Zeigt die Leiste des Faders (1 = Game, 2 = Chat, 3 = Music, 4 = Sample) bei den Stufen Pegel an (Stufen steigen: -46, -40, -34, -26, -20, -14 dBFS, je 0,8 s)? Wie hoch wird der Balken, wie viele LEDs je Stufe?
   - Frage 2: Fährt der Fader danach bei gleichbleibendem Ton von oben nach unten und zurück: wird die Leiste mit der Position kleiner (Pegel nach dem Fader) oder bleibt sie gleich (davor)?
   - Welcher Stil gefällt (Meter oder Verlauf+Meter)? Springt die Leiste flott genug?
   - Falls der Test verweigert: die Meldung im Terminal (Problem: …) und im Log `logs\goxlr-bridge.log`.

---
## Update Runde 2: Monitoring-Modus, Plugin, Fader-LEDs, Übersicht

Fertig und getestet (Details: DECISIONS D22-D25, ARCHITEKTUR, ROADMAP): Monitoring-Modus direct/wavelink, aufgeräumtes Stream-Deck-Plugin 0.2.0.0, Fader-LED-Designer, neue Übersicht.
Bitte zuerst die neue Version starten (`target\release\goxlr-bridge.exe run`; vorher `cargo build --release`, falls nicht schon geschehen) und das alte Plugin ersetzen.

**Am Gerät/Wave Link live geprüft (mit dir nicht nötig):** Umschalten direct/wavelink, Regler folgt live (255 -> 128 bei 50 %), Mute-Klick in Wave Link wirkt als Mute des Direkt-Signals (Zelle bleibt stumm), Zurückschalten stellt den Zustand vorher wieder her (Mikrofon im Personal Mix war stumm), Neustart nach hartem Beenden setzt direct wieder, LED-Befehle werden ohne Fehler angenommen, Meter-Abo mit `subId` wird angenommen.
**Nicht prüfbar ohne dich:** wie die LEDs aussehen, ob man sich in Direct gut hört (Latenz, Lautstärke), Meter-Werte unter Signal, Stream Deck.

### Testliste

1. **Monitoring** (Seite Gerät > Monitoring). Mic-Kanal "Mic", Mix "Personal Mix" sind schon eingetragen.
   1. "Direct" klicken, sprechen: hörst du dich ohne Verzögerung? Doppelt (Echo)? Falls doppelt: Mikrofon in Wave Link im Personal Mix steht auf stumm (das macht die Bridge).
   2. Lautstärke angleichen: Regler "Mic" im Personal Mix auf ca. 50 %, dann den Trim ändern, bis es so laut ist wie in Wave Link (Trim wirkt in dB, beim Erhöhen kommt eine Warnung).
   3. Den Wave-Link-Regler "Mic" im Personal Mix bewegen: Direkt-Lautstärke folgt sofort.
   4. Mute: In Wave Link die Mute-Taste "Mic" im Personal Mix klicken: Direkt-Signal ist stumm (Seite Gerät/Übersicht: "Dein Mute: Ja"), die Taste in Wave Link springt zurück auf "stumm" (das ist gewollt). Nochmal klicken: wieder hörbar. Dasselbe mit der Mute-Taste unter dem Fader, wenn der Mic-Slot in der aktiven Gruppe liegt.
   5. "Wave Link" klicken: Zustand wie vorher (Mic im Personal Mix wieder so, wie du ihn hattest).
   6. Tray-Icon, rechter Klick, "Beenden" im Modus Direct: Wave Link und GoXLR werden zurückgesetzt, im Log (`logs\goxlr-bridge.log`) steht "Beenden: Direct Monitoring ausgeschaltet ...". Neu starten: Direct ist wieder aktiv.
   7. Umschalten per Taste: Seite Tasten & Encoder, Taste wählen, Aktion "Monitoring-Modus" (Umschalten); am Stream Deck die Aktion "Monitoring-Modus".
2. **Stream Deck**: altes Plugin `GoXLR Bridge` in der App entfernen, dann `<Projektordner>\streamdeck\dist\com.goxlr-bridge.streamdeck.streamDeckPlugin` doppelklicken. Aktionen: Fadergruppe wählen, Nächste/Vorherige Gruppe, Ansicht umschalten, Monitoring-Modus, Bridge-Status (Port 47800 und Token in jedem Property Inspector eintragen; Token: Seite Stream Deck der Weboberfläche). Lesbarkeit der Tasten prüfen.
3. **LEDs neben den Fadern.** Zuerst schauen, was die Hardware tut:
   - `<Projektordner>\target\release\goxlr-bridge.exe led-probe 1` (Bridge muss laufen): Fader 1 zeigt 3 x 7 Sekunden ein Farbmuster in allen 14 Farbplätzen (Stil Verlauf, Zwei Farben, Meter). **Bitte beschreibe, was du in jeder Phase siehst** (nur zwei Farben? eine Farbe pro LED? Reihenfolge der Farben unten -> oben: rot, grün, blau, gelb, cyan, magenta, weiß, orange, violett, rosa, türkis, braun, gelbgrün, grau). Danach kommt die normale Anzeige zurück. Wenn einzelne LEDs ansteuerbar sind, kann ich echte Balken und mehrstufige Verläufe bauen.
   - Seite "Licht & Anzeige": Fader-LEDs, Vorlage wählen, "Am Gerät testen" (mit Fahrt). Prüfen: Farbe 1 unten, Farbe 2 oben? Falls vertauscht: "Farben unten/oben vertauschen" (Standard-Block).
   - "Relativ" nach Position (Grün-Gelb-Rot): Fader bewegen, die Leiste wird gelb/rot.
   - "Relativ" nach Wave-Link-Pegel: Test starten und laut sprechen/Musik spielen (Pegel des Slot-Ziels); falls nichts passiert, bitte Bescheid sagen.
4. **Übersicht**: Monitoring-Umschalter, Live-Fader mit LED-Leiste, "Letzte Warnungen".

#### Netzwerkzugriff (Weboberfläche im Heimnetz)
Die Bridge ändert die Windows-Firewall nie. Standard ist aus; lokal ändert sich nichts.
1. Bridge starten, `http://127.0.0.1:47800/` → **System** → Abschnitt **Netzwerkzugriff**.
2. Administrator-Passwort setzen (mindestens 10 Zeichen), optional ein Nur-Ansicht-Passwort (muss ein anderes sein).
3. **Im Netzwerk erreichbar** einschalten. Die erkannten privaten Adressen und URLs erscheinen (Port 47801).
4. Firewall: den angezeigten PowerShell-Befehl kopieren und in einer **Administrator**-PowerShell ausführen (Regel nur Profil „Privat“, nur Port 47801, nur diese .exe). Wieder entfernen mit dem angezeigten Entfernen-Befehl.
5. Am Handy (gleiches WLAN): die URL öffnen (`http://<PC-IP>:47801/`), anmelden. Prüfen: Übersicht, Gruppenwahl, Monitoring-Modus, Fader bewegen.
6. Mit dem Nur-Ansicht-Passwort anmelden: sehen ja, bedienen nein. System/Gerät-Experimente/Stream Deck nur am PC.
7. Falsches Passwort 5× eingeben → Sperre mit Wartezeit; danach geht es wieder.
8. Sitzung in der System-Seite widerrufen → das Handy landet beim nächsten Klick wieder im Login. „Alle abmelden“ ebenso.
9. mDNS einschalten (Name z. B. `goxlr-bridge`) → `http://goxlr-bridge.local:47801/` (Firewall-Befehl danach neu anzeigen lassen: enthält dann zusätzlich UDP 5353).
10. Ausschalten: Schalter aus → Handy erreicht nichts mehr, Sitzungen sind beendet.
Hinweis: reines HTTP (kein TLS), nur im Heimnetz; von außen nur per VPN, nie per Portfreigabe.
Gegenprobe ohne Gerät: `tools\lantest.ps1` (siehe Kopf des Skripts; braucht `serve-only` mit eigenem Config-Ordner).

### Pegelanzeige über Ersatzsignal (Teil A)
Voraussetzung: Windows-Standardgerät ist kein `Game|Chat|Music|Sample (… GoXLR)` (bei dir erledigt).
1. Bridge neu bauen und starten: Tray, rechter Klick, Beenden; dann
   `cd <Projektordner>; cargo build --release; .\target\release\goxlr-bridge.exe run`
2. `http://127.0.0.1:47800/#/licht` → **Pegelanzeige über Ersatzsignal** einschalten, **Vorlage „Aussteuerung“ als Standard** (oder „Einfarbig“) klicken, **Speichern**.
3. Musik in Wave Link abspielen: die Leiste des Faders, der diesen Kanal steuert, springt mit; Fader runter = kürzer.
4. Gruppe wechseln (Taste/Stream Deck/Übersicht): kein stehenbleibender alter Pegel, die Leisten folgen den neuen Kanälen. Leerer Slot = keine Anzeige.
5. Gegenprobe Sicherheit: in Windows `Chat (… GoXLR)` als Standardgerät wählen → innerhalb ~1 s Stille, Warnung in der Übersicht und im Log; zurückstellen → läuft wieder.
6. Ausschalten: Schalter aus, Speichern → Fader liegen wieder auf den konfigurierten Kanälen.
Bekannt: Der Stil `meter` färbt am Gerät nur die ganze Leiste, `gradient_meter` zeigt den Balken. Die Vorschau in der Oberfläche ist eine Näherung.
### Line In, Console, Line Out (Teil B)
1. Neue Version läuft (siehe oben). Die Konfiguration wird beim Laden auf Schema 2 umgestellt und beim nächsten Speichern so geschrieben (Backup in `backups\`); am Gerät ändert sich dabei nichts.
2. `http://127.0.0.1:47800/#/geraet` → Tabelle **Belegung** prüfen (Fader 1-4 = Game/Chat/Music/Sample, Chat Mic = Mikrofon, Broadcast Stream Mix = Line In, Sampler = Console).
3. **Line In** einschalten, Pegel zunächst niedrig (z. B. 120), Speichern (Bestätigung erscheint bei Sprüngen). In Wave Link den Eingang „Broadcast Stream Mix (… GoXLR)“ hinzufügen (das machst du selbst, die Bridge legt in Wave Link nichts an) und prüfen, dass das Line-In-Signal ankommt.
4. **Direkt abhören** für Line In an → Signal im Kopfhörer ohne Latenz. Ist „Broadcast Stream Mix“ auch im Monitor-Mix hörbar, erscheint der Doppelhören-Hinweis.
5. **Console** genauso (kommt als „Sampler (… GoXLR)“ an).
6. **Line Out**: „Kopie des Kopfhörers“, Pegel bei 0 beginnen und langsam erhöhen (Boxen/zweiter Kopfhörer angeschlossen). Optional „Direct Monitoring auch auf Line Out“ (nur im Modus Direct).
7. Gegenprobe Prüfung: in `config.json` z. B. `"faders": ["line_in", ...]` eintragen und speichern → die Bridge ignoriert die Datei mit klarer Meldung im Log (Seite System) und behält die alte Konfiguration.
### Farben, Ausschlag, Autostart (Runde 5)
1. Neue Version läuft (ich starte sie neu, siehe Chat). Leiste mit Vorlage „Aussteuerung“: **unten Grün, oben Rot**, die Vorschau unter „Licht & Anzeige“ zeigt dasselbe.
2. `http://127.0.0.1:47800/#/licht` → „Fader-LEDs: Standard“ (oder Gruppe/Slot): Abschnitt **Ausschlag der Pegelanzeige**: Empfindlichkeit (z. B. +6 dB für leise Quellen), Anzeigebereich (z. B. ab -48 dB), Abfallzeit (z. B. 300 ms), Spitzenhaltung (z. B. 500 ms). Die Live-Vorschau daneben folgt sofort; **Am Gerät testen** zeigt es 12 s am Fader, **Speichern** übernimmt es.
3. Autostart: System → **Mit Windows starten** einschalten, PC neu starten bzw. ab- und wieder anmelden → Tray-Symbol erscheint, kein Konsolenfenster bleibt offen, `http://127.0.0.1:47800/` erreichbar. Wichtig: der Eintrag zeigt auf `target\release\goxlr-bridge.exe`; für `cargo build --release` die Bridge vorher über das Tray beenden.

## Am Gerät testen

### Ziel-Aktionen (Teil 1)
Vorher: Bridge mit der neuen Version läuft (siehe Chat), Wave Link offen.
1. `http://127.0.0.1:47800/#/tasten` → Taste **Cough** wählen → Vorlage „Mikrofon stumm (GoXLR-Verhalten)“ → „Überall“ → Übernehmen → **Speichern**.
2. Cough kurz drücken: in Wave Link ist der Mikrofon-Kanal (Master) stumm, Cough-LED **rot**. Nochmal kurz: wieder laut, LED aus.
3. Im Modus Direct: kurz drücken → du hörst dich auch im Kopfhörer nicht mehr (Direkt-Signal mit stumm). Wieder drücken → hörbar.
4. In Wave Link das Mikrofon nur im Stream-Mix stumm schalten → Cough-LED **orange** (teilweise). Cough drücken → Master stumm (rot).
5. Vorlage mit „Nur Stream Mix“ übernehmen, speichern: kurz drücken = nur Mikrofon im Stream-Mix stumm. **0,5 s halten** = überall stumm (LED **blinkt** rot), loslassen ändert nichts; ein kurzer Druck hebt alles auf (auch das Stumm im Stream-Mix). Dafür beim Verhalten „Umschalten“ wählen, Standard der Vorlage ist jetzt „Halten“ (stumm, solange gedrückt).
6. Eine Taste mit Verhalten „stumm solange gedrückt“ belegen: gedrückt = stumm, loslassen = vorheriger Zustand.
7. Encoder (z. B. Reverb) auf ein Ziel mit „Relativ ändern“ ±5 % legen: jede Rastung ändert den Wave-Link-Pegel; liegt ein Fader auf demselben Ziel, fährt er mit.
Zurücksetzen: die Tastenbelegung wieder auf den vorherigen Stand („Auf gespeicherten Stand“ vor dem Speichern bzw. alte Belegung auswählen).

### GoXLR dunkel bei Standby/Shutdown (Teil 2)
Ohne echten Standby (ich löse nie Standby aus; diese Schritte kann ich selbst prüfen, siehe Chat):
1. `http://127.0.0.1:47800/#/licht` → „GoXLR dunkel, wenn der PC schläft“ → **Testen: 5 Sekunden dunkel**. Alle LEDs und Scribbles aus, nach 5 s alles wieder da.
Mit echtem Standby (machst du selbst):
2. Start → Ein/Aus → **Energie sparen**. Kurz bevor der Bildschirm ausgeht, sollte der GoXLR dunkel werden.
3. PC wecken, anmelden. Nach wenigen Sekunden: LEDs, Scribbles, Fader-Positionen wieder da, Ton im Kopfhörer, Pegelanzeige läuft.
4. Log prüfen (`logs\goxlr-bridge.log` oder Seite System):
   - `Standby/Ruhezustand: GoXLR abgedunkelt in … ms, Ersatzsignal gestoppt` (Zeit unter etwa 500 ms ist gut, über 1500 ms steht dort „nicht bestätigt“).
   - nach dem Aufwachen: `Watchdog: Prozess stand … s still (Standby oder Ruhezustand), Zeiten neu gesetzt` (kein „Kern hängt“, kein Neustart durch den Watchdog),
   - `Aufwachen: Anzeige wird wiederhergestellt` und `Nach dem Standby: GoXLR-Konfiguration wird neu geschrieben, Wave Link neu verbunden`,
   - danach `GoXLR verbunden …` bzw. `GoXLR-Konfiguration neu geschrieben` und `Wave Link verbunden …`.
5. Herunterfahren: beim nächsten Herunterfahren auf den GoXLR schauen (wird dunkel, bevor der PC aus ist). Nach dem nächsten Start im Log nach `Herunterfahren/Neustart/Abmelden: GoXLR abgedunkelt in … ms` und `Windows beendet die Sitzung: Aufräumen … nach … ms` suchen.
6. Optional: Schalter „Auch bei Bildschirmsperre“ an, speichern, **Win+L** → GoXLR dunkel; entsperren → wieder da.

### Stream Deck „Ziel steuern“ (Teil 3)
1. Plugin installieren: Doppelklick auf `<Projektordner>\streamdeck\dist\com.goxlr-bridge.streamdeck.streamDeckPlugin` (Version 0.3.0.0, ersetzt die alte).
2. Aktion **GoXLR Bridge → Ziel steuern** auf eine Taste ziehen. Im Property Inspector **Vorlage: Mikrofon stumm** klicken (Port/Token wie bei den anderen Aktionen).
3. Taste drücken: Mikrofon in Wave Link stumm, Taste **rot** „stumm“. Gleichzeitig zeigt die Cough-Taste am GoXLR rot (falls dort dieselbe Vorlage liegt). In Wave Link wieder einschalten → Taste wird „laut“.
4. Eine zweite Taste: Ziel „Zelle“, Kanal z. B. Music, Mix z. B. Stream Mix, Taste „Wert setzen“ 30 % → drücken: Pegel 30 %, Taste aktiv.
5. Stream Deck +: Aktion auf einen Dial legen, Ziel wählen. Drehen ändert den Pegel (Anzeige in %), Drücken schaltet stumm.
6. Halten testen: Stumm „stumm solange gedrückt“ → gedrückt halten = stumm, loslassen = vorher.

### Fader auf 0 beim Abdunkeln
1. Licht & Anzeige: Schalter „Fader dabei auf 0 fahren“ ist an (Standard). „Testen: 5 Sekunden dunkel“ drücken.
2. Erwartet: LEDs aus, danach fahren alle vier Fader nach unten; nach 5 s fahren sie auf ihre Positionen zurück. Die Pegel in Wave Link ändern sich dabei nicht.
3. Log: `… abgedunkelt in … ms, Fader auf 0, Ersatzsignal gestoppt`.

### Blinken der Cough-Taste (D31)
1. Cough-Taste mit Verhalten „Umschalten“ belegt (deine aktuelle Belegung passt): 0,5 s halten.
2. Erwartet: Taste blinkt, Mikrofon in Wave Link überall stumm. Prüfen: In welchen Farben blinkt sie (Rot/Schwarz?), und ist das gut sichtbar?
3. Kurz drücken: Blinken aus, Mikrofon überall frei. Das Blinken selbst macht die Firmware; ob es so aussieht, steht nicht im Quellcode.

### Fader-Mute-Tasten wie im Utility
1. Mute-Taste von Fader 1 drücken und halten, nach kurzer Zeit loslassen: Es wird erst beim Loslassen stumm, LED rot, der Fader bleibt stehen. Nochmal kurz: wieder laut.
2. Mute-Taste 0,5 s halten: Der Kanal wird überall stumm und die LED **blinkt**, der Fader bleibt stehen. Loslassen ändert nichts. Ein kurzer Druck hebt alles auf.
3. In Wave Link während des Blinkens das Master-Stumm des Kanals aufheben: Das Blinken endet.

### Stumm auch am GoXLR (Standard aus)
1. Seite Gerät, Bereich Monitoring: „Bei ‚überall stumm‘ auch am GoXLR stummschalten“ an, speichern. Windows-Aufnahme oder Discord direkt auf „Chat Mic (… GoXLR)“ stellen und den Pegel beobachten.
2. Cough 0,5 s halten: Im Status steht „Mic-Kanal am GoXLR: stumm“, das Aufnahmeprogramm bekommt Stille. Im Modus Direct hörst du dich nicht mehr.
3. Kurz drücken: „frei“, das Programm hört dich wieder, du dich auch.
4. Gegenprobe: Stumm nur im Chat Mix (kurzer Druck) lässt den Mic-Kanal frei.
5. Während „stumm“: `Konfiguration neu schreiben` (Seite Gerät) ausführen, es muss stumm bleiben. Dann Master in Wave Link aufheben: Das Gerät wird frei.

### Farben
1. Seite **Farben** (`http://127.0.0.1:47800/#/farben`). Es muss alles aussehen wie vorher, solange nichts eingestellt ist: Prüfe am Gerät, ob sich nach dem Update eine Taste verändert hat.
2. Cough anklicken, „An (stumm)“ auf Grün, unten „Tasten: alle an“ und „10 Sekunden am Gerät zeigen“: Cough leuchtet grün, danach ist alles wie vorher. Nichts wurde gespeichert.
3. „Tasten: alle blinkend“ testen: Wie sieht das Blinken aus, mit und ohne „Blinkend, zweite Farbe“? (Steht nicht im Quellcode.)
4. „Wenn aus“ am Schema umstellen (gedimmt, hell, dunkel), mit „alle aus“ ansehen.
5. Taste ohne Belegung (z. B. Clear): „Feste Farbe“, speichern; sie leuchtet dauerhaft. Wieder „Aus“.
6. Encoder Pitch: Aktiv, Inaktiv, Knopf je eigene Farbe, testen: Welcher Teil leuchtet wie? Logo und Scribble 1 ebenso.
7. „Auf alle Tasten anwenden“, Vorlage speichern, Farben ändern, Vorlage laden. Speichern, Bridge neu starten: Farben bleiben.
8. Mute testen: Die Stummfarbe erscheint weiter nur, wenn wirklich stumm ist.

### Fader-Latenz
1. Seite System, „Fader-Latenz messen“: starten, 10 s verschiedene Fader bewegen, „Beenden und anzeigen“. Erwartet: Gesamt bis Wave Link im Median unter 30 ms, auch im Spiel.
2. Gefühl prüfen: Reagiert Wave Link beim Schieben ohne spürbare Verzögerung? Springt der Pegel, ruckelt der Fader, oder läuft er dir davon? Bewegt sich ein Fader nach dem Loslassen von selbst?
3. Tasten und Encoder reagieren wie vorher? (Sie werden jetzt auch per Benachrichtigung gelesen.) Im Log steht beim Start „per Treiber-Benachrichtigung“.

## Offene Fragen
- Farbzuordnung unten/oben und die Darstellung von "Zwei Farben" sind Annahmen (D24); der LED-Probe klärt, ob mehr möglich ist.
- Bar-Pegelanzeige (echte Balken) hängt am Ergebnis des Probes (ROADMAP).

---


## Update nach deinem Feedback (2026-10-24, Runde 1)

Geändert: Reset-/Hänger-Härtung (D16-D18), GoXLR-Effekte neutral (D19), Direct Monitoring (D20), Git (D21). Neu zu prüfen, mit `target\release\goxlr-bridge.exe run`:

1. **Stimme**: ins PodMic sprechen. Klingt sie jetzt normal? (Effekte werden beim Start neutral geschrieben, im Log steht nichts Besonderes dazu; bei Problemen `goxlr-bridge effects-test` ohne `run` zeigt, ob die Encoder weiter melden.)
2. **Gain neu messen**: `powershell -File <Projektordner>\meter.ps1` bei Gain 40, dann 50 (gleich laut sprechen). Ist der Unterschied jetzt eher 10 dB?
3. **Encoder**: Echo-/Gender-/Pitch-/Reverb-Encoder drehen: `goxlr-bridge monitor` zeigt weiter Werte, die Stimme ändert sich nicht.
4. **Direct Monitoring** (Seite Gerät): einschalten, Pegel langsam erhöhen, Latenz prüfen. Mikrofon im Wave-Link-Monitor-Mix (Personal Mix) stummschalten, sonst doppelt.
5. **Logs**: `<Projektordner>\logs\goxlr-bridge.log` (auch Seite System). Tritt "GoXLR-Befehlszähler wurde zurückgesetzt" wieder auf, steht dort der Verlauf der letzten Anfragen und die Liste laufender GoXLR-/Elgato-Programme. Bitte die Zeilen schicken.
6. **Hänger**: Falls die Bridge wieder nicht reagiert: Log zeigt "Watchdog: ... reagiert seit N s nicht (zuletzt: ...)", nach 30-90 s startet sie sich selbst neu.

---

# Stand nach dem Nachtlauf (2026-10-24)

Stand nach dem Nachtlauf (2026-10-24). Details zu Entscheidungen: `DECISIONS.md`.

## Fertig und getestet (mit echter Hardware, soweit ich ohne dich konnte)

- **Wave-Link-API**: Events und Schreibzugriff dokumentiert (`ARCHITEKTUR.md`), Ausgangszustand nach Tests verifiziert wiederhergestellt.
- **Kern** (`engine.rs`, `model.rs`, `configstore.rs`): 46 Unit-Tests mit Mocks, alle grün.
- **Fader <-> Wave Link**, live gegen deinen GoXLR und Wave Link geprüft:
  Software-Pegel 0,6 -> Fader 153; externe Änderung in Wave Link auf 0,3 -> Fader 77; Rückstellen auf 1,0 -> Fader 255.
  Mute per Action (an/aus), Gruppenwechsel fährt die Fader auf die aktuellen Werte, leere Zellen -> Fader 0.
- **Lokale API** (REST + WebSocket): Token, Host-/Origin-Prüfung (401/403 getestet), 422 bei ungültigen Actions, `action_result`.
- **Weboberfläche** (Preact): alle 7 Bereiche laden mit echten Daten (Screenshots per headless Chrome geprüft), Geräteschema-Fehler behoben.
- **Stream-Deck-Plugin**: gebaut, validiert (`streamdeck validate`), Protokoll gegen den echten Server getestet (hello, Zähler, Actions). Nicht in der App installiert.
- **Tray**, **Autostart** (vorbereitet, aus), **Release-Build** mit eingebetteter Oberfläche (`target\release\goxlr-bridge.exe`).
- Start von GoXLR-Konfiguration (Mic, Routing, Fader-Zuweisung) wie in Meilenstein 1b; Gain 50 und Kopfhörer 100 aus deiner alten config.toml übernommen.

## Nicht getestet (kann ich nicht)

- Von Hand bewegte Fader (Touch-Timeout, Totband), Tasten drücken, Encoder.
- **LED-Farben und Scribble-Strips**: Befehle laufen fehlerfrei, aussehen kann ich es nicht prüfen (Byte-Reihenfolge der Farben und Bit-Polarität sind aus dem Utility abgeleitet, DECISIONS D9).
- Reset des GoXLR (Netzteil ziehen) und Neustart von Wave Link (Wiederverbindung ist gebaut, nicht erprobt).
- Stream-Deck-Plugin in der App, Tray-Icon im Alltag, Mikropegel-Skala (D10), Hören.

## Deine Testliste

Vorbereitung (PowerShell):
```powershell
# falls noch eine alte Instanz läuft
Get-Process goxlr-bridge -ErrorAction SilentlyContinue | Stop-Process
# GoXLR-App/Utility dürfen nicht laufen. Starten:
<Projektordner>\target\release\goxlr-bridge.exe run
```
Danach erscheint ein Tray-Icon (Schieberegler, grün = GoXLR und Wave Link verbunden). Linksklick öffnet <http://127.0.0.1:47800/>.
Logs: Seite "System" oder das PowerShell-Fenster. Beenden: Tray, rechter Klick, "Beenden".

1. **Start**: Fader fahren auf die Wave-Link-Pegel von "Personal Mix" (System, Music, Game, Browser). Music steht auf 0, weil der Kanal in Personal Mix keine Zelle hat.
2. **Fader -> Wave Link**: Fader 1 von Hand bewegen, in Wave Link den Regler "System" im Personal Mix ansehen. Hörst du die Änderung? Kein Zittern am Fader?
3. **Wave Link -> Fader**: in Wave Link einen Regler ziehen; der Fader soll nachfahren. Während du den Fader festhältst, darf der Motor nicht dagegen arbeiten (1,5 s Pause).
4. **Mute-Tasten** unter den Fadern: Mute in Wave Link, LED rot. Nochmal drücken hebt es auf.
5. **Gruppen**: Sampler-Bank A/B/C wählen Gruppe 1/2/3; die Fader springen. Prüfe: LED der aktiven Bank hell, Scribble zeigt Gruppen- und Slot-Name.
   Falls Scribbles invertiert oder Farben vertauscht aussehen (Rot/Blau): bitte notieren, es ist je eine Konstante in `src\led.rs` (`put`, `render_scribble`).
6. **Weboberfläche**: Fadergruppen bearbeiten (Typ "Frei", Kurve "log", Min/Max), speichern; Tasten & Encoder belegen (z. B. Echo-Encoder cw/ccw = `slot.level.step` Slot 1);
   Gerät: nur ansehen, Gain/Kopfhörer nicht erhöhen.
7. **Mikropegel**: ins PodMic sprechen und in der Übersicht den Balken ansehen. Zu schwach/zu stark -> sag mir, ich ändere die Skala (D10).
8. **Reset-Test** (wichtig): GoXLR-Netzteil ziehen und wieder einstecken. Nach wenigen Sekunden sollten Log-Einträge "GoXLR verbunden" und Audio (System -> Kopfhörer, Mic -> Chat Mic) wieder da sein.
9. **Wave Link neu starten**: Log zeigt Trennung und danach "Wave Link verbunden".
10. **Stream Deck**: Datei `<Projektordner>\streamdeck\dist\com.goxlr-bridge.streamdeck.streamDeckPlugin` doppelklicken (oder auf der Seite
    "Stream Deck" der Weboberfläche herunterladen). Aktion "Fadergruppe wählen" auf eine Taste ziehen, im Property Inspector Port `47800` und das Token eintragen
    (Token: Seite "Stream Deck" der Weboberfläche, "Anzeigen"). Taste drücken -> Gruppe wechselt, Taste zeigt Name und aktiv.
11. **Autostart** (optional): Seite "System", Schalter "Mit Windows starten".

Hilfsbefehle:
```powershell
cd <Projektordner>
.\target\release\goxlr-bridge.exe status          # Status von run
.\target\release\goxlr-bridge.exe monitor         # Tasten/Fader live (Strg+C beendet)
.\target\release\goxlr-bridge.exe level 10        # Mikropegel 10 s
.\target\release\goxlr-bridge.exe wavelink dump   # Wave-Link-Zustand
powershell -File tools\snapshot.ps1 vorher        # Snapshot des Projekts
```

## Offene Fragen

1. Mikropegel-Skala (D10) und LED-/Scribble-Darstellung (D9) brauchen deine Augen/Ohren.
2. `levelMeterChanged` ist in Wave Link 3.5 nicht abonnierbar (D8): Pegelanzeige bleibt Roadmap.
3. git: Soll ich es installieren (`winget install Git.Git`)? Bis dahin gibt es `.snapshots\*.zip` (D1).
4. Gain-Wirkung (40 -> 50 brachte nur ca. +2 dB laut deiner Messung) ist weiterhin ungeklärt.
5. Gruppenfarbe/Slot-Farbe: leer = Standardgrün; wenn du Farben willst, in der Oberfläche setzen.

## Wichtige Dateien

- Start: `<Projektordner>\target\release\goxlr-bridge.exe run`
- Konfiguration: `<Projektordner>\config.json` (Backups in `backups\`)
- Plugin: `<Projektordner>\streamdeck\dist\com.goxlr-bridge.streamdeck.streamDeckPlugin`
- Snapshots: `<Projektordner>\.snapshots\`
