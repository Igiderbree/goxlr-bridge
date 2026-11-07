# STATUS

Stand November 2026: Die Bridge läuft täglich beim Nutzer, Autostart aktiv, Netzwerkzugriff funktioniert, Gain passt.

## In Betrieb
- GoXLR Full als Controller für Wave Link 3 (Fader, Tasten, Encoder, Scribbles, LEDs), Audio über den Windows-UAC2-Treiber.
- Weboberfläche und lokale API, Netzwerkzugriff mit Anmeldung, Tray, Autostart.
- Stream-Deck-Plugin, Ziel-Aktionen, Monitoring direct/wavelink, Pegelanzeige über Ersatzsignal, Abdunkeln bei Standby und Herunterfahren.

## Nicht mehr verfolgt
Entscheidung des Nutzers. Vorhandener Code bleibt und wird nicht entfernt; es wird nur nichts mehr daran weiterentwickelt oder am Gerät getestet.

| Thema | Stand |
|---|---|
| OpenDeck und Stream-Deck-Plugins auf GoXLR-Tasten | nicht gebaut, nicht geplant |
| Home Assistant / MQTT | nicht gebaut, nicht geplant |
| Line Out und Console | gebaut (Seite Gerät, Belegung), vorerst nicht genutzt; die Testschritte dazu in `MORGEN.md` sind damit optional |

Offene Ideen stehen in `ROADMAP.md`, Entscheidungen in `DECISIONS.md`, Testschritte in `MORGEN.md`.

## Bekannte Risiken
- Smart App Control kann eine neu gebaute, unsignierte Bridge blockieren (DECISIONS D37). Dann startet sie auch beim Autostart nicht; im Zweifel nach einem PC-Neustart prüfen, ob sie läuft.

