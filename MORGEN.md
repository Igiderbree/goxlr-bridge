# MORGEN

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
