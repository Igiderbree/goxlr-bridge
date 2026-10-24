# Designregeln für die Weboberfläche

Sprache: Deutsch. Sachlich und modern, wie ein gutes Werkzeug (Vorbild: Einstellungs-/Admin-Oberflächen
von Entwicklerwerkzeugen), nicht altbacken.

Verboten: Verläufe, Glas-/Blur-Effekte, Emojis, Marketingtexte, riesige Karten mit Icons, dekorative Illustrationen,
Schatten-Orgien, bunte Dashboards.

Vorgaben:
- Systemschrift: `font-family: "Segoe UI Variable", "Segoe UI", system-ui, sans-serif`. Keine Webfonts.
- Farben: neutrale Grautöne + EINE Akzentfarbe (z. B. ein ruhiges Blau). Zusätzlich nur Zustandsfarben
  (verbunden/Warnung/Fehler), sparsam. Hell/Dunkel nach System (`prefers-color-scheme`), alles über CSS-Variablen.
- 8-px-Raster für Abstände, Radius klein (4 px), 1-px-Linien statt Schatten.
- Dichte, aber ruhige Formulare und Tabellen. Beschriftungen über den Feldern, kurz und konkret.
- Klare Zustände: verbunden / verbindet / getrennt / Fehler als kleine Statuspunkte mit Text, nie nur Farbe.
- Tastaturbedienbar: sichtbarer Fokusring, sinnvolle Tab-Reihenfolge, Escape schließt Dialoge, echte `button`/`label`.
- Kontrast mindestens WCAG AA. Kein Layout-Springen beim Laden.
- Navigation: schmale Seitenleiste links (Übersicht, Fadergruppen, Tasten & Encoder, Gerät, Licht & Anzeige,
  Stream Deck, System). Kein Hamburger-Menü auf dem Desktop.
- Stack: Preact + Vite + TypeScript, möglichst wenige Abhängigkeiten, kein UI-Framework wie MUI/Bootstrap.
- Alles muss offline laufen (keine CDN-Aufrufe), Build-Ergebnis in `web/dist`.
