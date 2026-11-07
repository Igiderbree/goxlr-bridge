# ROADMAP

Nicht gebaut, aber die Architektur hält dafür Platz frei (Skizzen). Aktueller Stand: `STATUS.md`.

## Nicht mehr verfolgt
Entscheidung des Nutzers (November 2026). Vorhandener Code bleibt.
- OpenDeck und Stream-Deck-Plugins auf GoXLR-Tasten
- Home Assistant / MQTT
- Line Out und Console: gebaut, vorerst nicht genutzt

## Profile
Sätze von Gruppen + Tasten-/Encoder-Belegung ("Gaming", "Stream"). `Config` bekommt `profiles: {name: ProfileData}` und
`active_profile`; `groups`, `buttons`, `encoders` wandern in `ProfileData` (Schema-Migration 1 -> 2). Neue Action `profile.select{id}`.
Die Engine tauscht beim Wechsel die aktive `ProfileData` (wie `set_config`), Geräteabschnitt bleibt global.

## Automatischer Gruppenwechsel nach fokussierter App
Wave Link meldet `focusedAppChanged {id,name}` (Abo funktioniert, getestet). Neues Konfigfeld `rules: [{app, group}]`; die Engine reagiert auf ein
neues `AudioEvent::Focused`. Der `WaveLinkAdapter` empfängt das Event bereits, wirft es aber noch weg. Regel "manuelle Wahl hat Vorrang für N Minuten".

## Pegelanzeige auf LEDs/Scribbles
`levelMeterChanged` ließ sich in Interface-Revision 2 nicht abonnieren (alle Parameterformen -32602). Erst klären (Stream-Deck-Plugin von Elgato mitschneiden
oder neuere Wave-Link-Version). Alternativ: Mikropegel des GoXLR (`GetMicrophoneLevel`) und die FadeMeter-LEDs (`SetFaderDisplayMode`) nutzen.

## Makros und Szenen
`Action::Macro{steps:[Action]}` und `Action::Scene{id}` (Szene = Menge von Pegeln/Mutes, die per `AudioCmd` gesetzt werden). Die Registry
(`api::registry`) beschreibt Parameter bereits generisch; das UI braucht nur einen Listen-Editor.

## OBS WebSocket
OBS-Adapter als zusätzliche `AudioBackend`-ähnliche Senke am Bus (Szenenwechsel -> `group.select`).

## Soundboard / Sampler-Pads -> Wave-Link-Soundboard
Pads (`SamplerTopLeft` ... `SamplerBottomRight`) als Buttons mit neuer Action `soundboard.play{id}`; Wave Link 3 bietet dafür eine API, die noch
nicht erkundet ist (`getInputDevices` zeigt "Sample"-Geräte).

## Weitere Controller und Audio-Backends
GoXLR Mini (PID 0x8FE4 wird schon gefunden; 4 Fader ohne Tasten-LEDs der Full-Variante, Colour-Map 328/Mini-Layout fehlt), Stream Deck + Dials
als `ControllerDevice`, andere Mischpulte (VoiceMeeter, Windows-Mixer) als `AudioBackend`. Die Engine kennt nur Slots, Targets und Levels.

## Kleinere Punkte
- Legacy-Farbkarte (328 Byte) für Firmware < 1.3.40.
- Fader-Zielnamen per Kanalname statt Id speichern (Ids von Hardware-Kanälen können sich bei Treiberwechsel ändern).
- Encoder-Aktionen mit Beschleunigung, Schrittweite je Encoder.

## Stream Deck: weitere Ideen
Bewusst nur, was das offizielle Wave-Link-Plugin nicht kann (siehe DECISIONS D23).
- Dial/Touchstrip auf dem Stream Deck +: aktive Gruppe und Slot-Namen anzeigen, Dial 1-4 = Slots der aktiven Gruppe (Pegel, Druck = Mute), Wechsel der Gruppe per Touch.
- Taste "Mic-Monitor-Trim" (Dial): Trim des Direkt-Signals live ändern, mit Anzeige in dB.
- Taste "Direkt-Mute": Mute des Direkt-Signals (`monitoring.user_mute`) unabhängig vom Modus.
- Tasten mit Live-Pegel (Farbe) der aktiven Gruppe (braucht die Meter, siehe unten).
- Szenen/Makros (siehe oben), "Gruppe nach fokussierter App" als Umschalter.
- Taste "LED-Test" für den Gerätetest, Taste "GoXLR neu schreiben" (`device.reapply`).
- Optional wieder aufnehmbar, falls gewünscht: "Beliebige Action" (Registry-gesteuert) und "Slot stumm".

## Fader-LEDs: was nicht geht und warum
- **Echter Pegelbalken**: Die Firmware kennt nur Position (Gradient/TwoColour) oder ihren eigenen Pegel (Meter) und je Fader zwei Farben. Es gibt keinen Befehl, der einzelne LEDs oder die Balkenlänge setzt (das Utility schreibt auch nur zwei Farbplätze je Fader, obwohl die Farbkarte seit 1.3.40 14 Plätze je Fader reserviert). Wave-Link-Pegel sind seit Aufgabe 3c verfügbar und färben die Leiste ein.
- **Mögliche Experimente**: (1) Die 12 weiteren Farbplätze je Fader am Gerät beschreiben und beobachten, ob sie einzelne LEDs steuern (dann wären Balken und mehrstufige Verläufe direkt möglich). Dafür ein Probe-Befehl mit Farbmuster und Rückmeldung des Nutzers. (2) Den Meter-Stil mit Audio füttern: Ein Fader-Kanal, der Wave-Link-Audio trägt, würde den GoXLR-Pegel zeigen (Routing über einen echten GoXLR-Kanal, aufwendig und mit Latenz).