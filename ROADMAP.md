# ROADMAP

Nicht gebaut, aber die Architektur hält dafür Platz frei (Skizzen).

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

## Home Assistant / MQTT, OBS WebSocket
Weitere Frontends/Adapter am Bus: MQTT-Client veröffentlicht den Snapshot und nimmt Actions an (`Msg::Action`); OBS-Adapter als zusätzliche
`AudioBackend`-ähnliche Senke (Szenenwechsel -> `group.select`).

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
