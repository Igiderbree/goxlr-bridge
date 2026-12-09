# Fremde Werke

## goxlr-utility (Referenz, kein Code übernommen)

<https://github.com/GoXLR-on-Linux/goxlr-utility>, MIT-Lizenz, © 2022-2024 Craig McLure, Nathan Adams.

Genutzt als Quelle für Protokollwissen: Command-IDs, Datenformate, Verhalten von Cough- und Fader-Mute-Tasten. Es wird kein Code des
Utility mitgeliefert und keine seiner Bibliotheken eingebunden. Wo ein Format daraus stammt, nennt die Quelldatei die Stelle
(siehe auch `DECISIONS.md`, D31).

```
MIT License

Copyright (c) 2022-2024 Craig McLure, Nathan Adams

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Mitgelieferte Dateien

- `streamdeck/com.goxlr-bridge.streamdeck.sdPlugin/ui/sdpi-components.js`: sdpi-components v4.0.1, © Corsair Memory Inc. und
  Mitwirkende, MIT-Lizenz (<https://sdpi-components.dev>); enthält Lit, © 2019 Google LLC, BSD-3-Clause. Der Lizenzkopf steht in der Datei.

## Abhängigkeiten

Rust-Crates (`Cargo.toml`) und npm-Pakete (`web/package.json`, `streamdeck/package.json`) stehen unter ihren eigenen Lizenzen,
überwiegend MIT oder Apache-2.0. Sie werden beim Bauen geladen; die exe bettet die gebauten Teile ein.

## Marken

GoXLR ist eine Marke von TC-Helicon / Music Tribe, Wave Link und Stream Deck sind Marken von Corsair / Elgato. Dieses Projekt ist mit
keinem dieser Unternehmen verbunden. Zur Laufzeit wird die API-DLL des installierten TC-Helicon-Treibers geladen; sie wird nicht mitgeliefert.
