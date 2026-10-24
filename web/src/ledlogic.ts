// Reine Logik fuer die Fader-LEDs (API.md, Abschnitt "Fader-LEDs"). Keine UI.
import type { ColourStop, Config, FaderLed, FaderStyle, Group, LedState, LedTemplate, Slot, MeterTune } from './api';

export const MAX_STOPS = 8;
export const MIN_STOPS = 2;
export const LED_SEGMENTS = 14;
export const DEFAULT_COLOUR = '#00FF00';

const HEX = /^#[0-9a-fA-F]{6}$/;
export const isHex = (c: string) => HEX.test(c);

export type Rgb = [number, number, number];

export function hexToRgb(hex: string): Rgb {
  const h = isHex(hex) ? hex : DEFAULT_COLOUR;
  return [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16)];
}

export function rgbToHex(rgb: Rgb): string {
  return '#' + rgb.map((v) => Math.min(255, Math.max(0, Math.round(v))).toString(16).padStart(2, '0')).join('').toUpperCase();
}

/** Lineare Mischung je RGB-Kanal; t 0..1. */
export function lerpColour(a: string, b: string, t: number): string {
  const x = hexToRgb(a);
  const y = hexToRgb(b);
  return rgbToHex([0, 1, 2].map((i) => x[i]! + (y[i]! - x[i]!) * t) as Rgb);
}

/** Wert auf Sechzehntel runden (wie die Bridge). */
export function quantise(v: number): number {
  const c = Math.min(1, Math.max(0, Number.isFinite(v) ? v : 0));
  return Math.round(c * 16) / 16;
}

/** Farbe bei Wert v (0..1) ueber alle Stuetzpunkte: erst runden, dann linear je Kanal (API.md). */
export function colourAt(stops: ColourStop[], v: number): string {
  if (stops.length === 0) return DEFAULT_COLOUR;
  const q = quantise(v);
  const first = stops[0]!;
  if (q <= first.pos) return rgbToHex(hexToRgb(first.color));
  for (let i = 1; i < stops.length; i++) {
    const a = stops[i - 1]!;
    const b = stops[i]!;
    if (q <= b.pos) return b.pos === a.pos ? rgbToHex(hexToRgb(b.color)) : lerpColour(a.color, b.color, (q - a.pos) / (b.pos - a.pos));
  }
  return rgbToHex(hexToRgb(stops[stops.length - 1]!.color));
}

/** Stuetzpunkte pruefen (leer ist gueltig = einfarbig); liefert Fehlertexte. */
export function validateStops(stops: ColourStop[]): string[] {
  const e: string[] = [];
  if (stops.length === 0) return e;
  if (stops.length < MIN_STOPS) e.push('Mindestens 2 Stützpunkte (oder keiner für einfarbig)');
  if (stops.length > MAX_STOPS) e.push(`Höchstens ${MAX_STOPS} Stützpunkte`);
  if (stops.some((s) => !(typeof s.pos === 'number' && s.pos >= 0 && s.pos <= 1))) e.push('Position muss zwischen 0 und 1 liegen');
  if (stops.some((s) => !isHex(s.color))) e.push('Farbe muss #RRGGBB sein');
  for (let i = 1; i < stops.length; i++) {
    if (!(stops[i]!.pos > stops[i - 1]!.pos)) {
      e.push('Positionen müssen streng aufsteigend sein');
      break;
    }
  }
  return e;
}

export function validateLed(led: FaderLed): string[] {
  const e = validateStops(led.stops);
  if (!['two_colour', 'gradient', 'meter', 'gradient_meter'].includes(led.style)) e.push('Unbekannter Anzeigestil');
  if (!['static', 'relative'].includes(led.mode)) e.push('Unbekannter Modus');
  if (!['position', 'level'].includes(led.source)) e.push('Unbekannte Quelle');
  e.push(...validateMeter(led.meter));
  return e;
}

export const DEFAULT_METER: MeterTune = { gain_db: 0, floor_db: -60, release_ms: 0, hold_ms: 0 };
export const meterOf = (led: FaderLed): MeterTune => ({ ...DEFAULT_METER, ...(led.meter ?? {}) });

export function validateMeter(m: MeterTune | undefined): string[] {
  if (!m) return [];
  const e: string[] = [];
  if (!(m.gain_db >= -20 && m.gain_db <= 20)) e.push('Empfindlichkeit: -20 bis +20 dB');
  if (!(m.floor_db >= -72 && m.floor_db <= -12)) e.push('Anzeigebereich: untere Grenze -72 bis -12 dB');
  if (!(m.release_ms >= 0 && m.release_ms <= 5000) || !(m.hold_ms >= 0 && m.hold_ms <= 5000)) e.push('Abfall und Spitzenhaltung: 0 bis 5000 ms');
  return e;
}

/** Füllung der Leiste (0..1) für einen Wave-Link-Pegel, gleiche Formel wie die Bridge (ohne Ansprechverhalten). */
export function meterFill(meter: number | null | undefined, tune: MeterTune): number {
  const m = Math.min(1, Math.max(0, meter ?? 0));
  if (m <= 0) return 0;
  const db = 60 * m - 60 + Math.min(20, Math.max(-20, tune.gain_db));
  const floor = Math.min(-12, Math.max(-72, tune.floor_db));
  return Math.min(1, Math.max(0, (db - floor) / -floor));
}

export function defaultLed(): FaderLed {
  return { style: 'gradient', mode: 'static', source: 'position', stops: [] };
}

export const cloneLed = (l: FaderLed): FaderLed => ({ ...l, stops: l.stops.map((s) => ({ ...s })), ...(l.meter ? { meter: { ...l.meter } } : {}) });

/** Vererbung: Slot vor Gruppe vor Standard. */
export function resolveLed(display: FaderLed | undefined, group?: Pick<Group, 'fader_led'> | null, slot?: Pick<Slot, 'fader_led'> | null): FaderLed {
  return slot?.fader_led ?? group?.fader_led ?? display ?? defaultLed();
}

/** Woher kommt die wirksame Einstellung? */
export function ledOrigin(group?: Pick<Group, 'fader_led'> | null, slot?: Pick<Slot, 'fader_led'> | null): 'slot' | 'group' | 'display' {
  if (slot?.fader_led) return 'slot';
  if (group?.fader_led) return 'group';
  return 'display';
}

/** Die zwei Hardware-Farben (unten, oben), die fuer Konfiguration und Wert entstehen. */
export function ledColours(led: FaderLed, base: string | null | undefined, value: number): { one: string; two: string } {
  const fallback = base && isHex(base) ? base.toUpperCase() : DEFAULT_COLOUR;
  if (led.stops.length === 0) return { one: fallback, two: fallback };
  if (led.mode === 'relative') {
    const c = colourAt(led.stops, value);
    return { one: c, two: c };
  }
  return { one: led.stops[0]!.color.toUpperCase(), two: led.stops[led.stops.length - 1]!.color.toUpperCase() };
}

/** Der Hardware-Bit "gradient" des Stils (nur two_colour und meter haben keinen Verlauf). */
export const styleHasGradient = (s: FaderStyle) => s === 'gradient' || s === 'gradient_meter';
export const styleIsMeter = (s: FaderStyle) => s === 'meter' || s === 'gradient_meter';

/**
 * Balkenlänge der Vorschau: bei Pegel-Stilen und laufender Pegelanzeige über Ersatzsignal der
 * Wave-Link-Pegel nach dem Fader (der GoXLR misst nach dem Fader; Näherung), sonst die Faderposition.
 */
export function previewValue(style: FaderStyle, fader: number, meter: number | null | undefined, simPlaying: boolean, simFill?: number | null): number {
  const pos = Math.min(1, Math.max(0, fader / 255));
  if (!styleIsMeter(style) || !simPlaying) return pos;
  const fill = simFill ?? meter ?? 0;
  return Math.min(1, Math.max(0, fill * pos));
}

export interface Segment {
  color: string;
  lit: boolean;
}

/** 14 Segmente von unten (Index 0) nach oben. Leuchtet bis zur Position p (0..1). */
export function segments(style: FaderStyle, one: string, two: string, p: number, count = LED_SEGMENTS): Segment[] {
  const lit = Math.round(Math.min(1, Math.max(0, p)) * count);
  const out: Segment[] = [];
  for (let i = 0; i < count; i++) {
    const color = styleHasGradient(style) ? lerpColour(one, two, count > 1 ? i / (count - 1) : 0) : i < count / 2 ? one : two;
    out.push({ color, lit: i < lit });
  }
  return out;
}

export function ledStateFor(led: FaderLed, base: string | null | undefined, value: number): LedState {
  const c = ledColours(led, base, value);
  return { style: led.style, colour_one: c.one, colour_two: c.two };
}

/* Vorlagen (fest in der Oberflaeche) */
const S = (pos: number, color: string): ColourStop => ({ pos, color });
const GYR = [S(0, '#00FF00'), S(0.5, '#FFFF00'), S(1, '#FF0000')];

export interface BuiltinTemplate {
  id: string;
  name: string;
  led: FaderLed;
}

export const BUILTIN_TEMPLATES: BuiltinTemplate[] = [
  { id: 'builtin-group', name: 'Gruppenfarbe (einfarbig)', led: { style: 'gradient', mode: 'static', source: 'position', stops: [] } },
  { id: 'builtin-gyr-pos', name: 'Grün-Gelb-Rot (relativ, nach Position)', led: { style: 'two_colour', mode: 'relative', source: 'position', stops: GYR.map((s) => ({ ...s })) } },
  { id: 'builtin-gyr-level', name: 'Grün-Gelb-Rot (relativ, nach Pegel)', led: { style: 'two_colour', mode: 'relative', source: 'level', stops: GYR.map((s) => ({ ...s })) } },
  { id: 'builtin-green-red', name: 'Grün nach Rot (statisch)', led: { style: 'gradient', mode: 'static', source: 'position', stops: [S(0, '#00FF00'), S(1, '#FF0000')] } },
  { id: 'builtin-blue-red', name: 'Blau nach Rot (statisch)', led: { style: 'gradient', mode: 'static', source: 'position', stops: [S(0, '#0000FF'), S(1, '#FF0000')] } },
  { id: 'builtin-meter-gr', name: 'Aussteuerung (unten Grün, oben Rot)', led: { style: 'gradient_meter', mode: 'static', source: 'position', stops: [S(0, '#00FF00'), S(1, '#FF0000')] } },
  { id: 'builtin-meter-solid', name: 'Aussteuerung einfarbig (Slot-/Gruppenfarbe)', led: { style: 'gradient_meter', mode: 'static', source: 'position', stops: [] } },
  { id: 'builtin-cold-warm', name: 'Kalt nach Warm (relativ)', led: { style: 'two_colour', mode: 'relative', source: 'position', stops: [S(0, '#2E6BFF'), S(0.5, '#FFFFFF'), S(1, '#FF8A00')] } },
];

/** Vorlage anwenden = Werte kopieren. */
/** Vorlage anwenden; ein eingestellter Ausschlag (Empfindlichkeit usw.) bleibt erhalten. */
export const applyTemplate = (t: { led: FaderLed }, current?: FaderLed | null): FaderLed => {
  const l = cloneLed(t.led);
  return current?.meter ? { ...l, meter: { ...current.meter } } : l;
};

export function nextTemplateId(list: LedTemplate[]): string {
  const used = new Set(list.map((t) => t.id));
  for (let i = 1; ; i++) if (!used.has(`t${i}`)) return `t${i}`;
}

export function addTemplate(list: LedTemplate[], name: string, led: FaderLed): LedTemplate[] {
  return [...list, { id: nextTemplateId(list), name: name.trim(), led: cloneLed(led) }];
}
export function renameTemplate(list: LedTemplate[], id: string, name: string): LedTemplate[] {
  return list.map((t) => (t.id === id ? { ...t, name: name.trim() } : t));
}
export function removeTemplate(list: LedTemplate[], id: string): LedTemplate[] {
  return list.filter((t) => t.id !== id);
}

/** Gleiche Einstellung? (Vergleich fuer die Anzeige der aktiven Vorlage.) */
export function sameLed(a: FaderLed, b: FaderLed): boolean {
  return JSON.stringify(normalise(a)) === JSON.stringify(normalise(b));
}
function normalise(l: FaderLed) {
  return { style: l.style, mode: l.mode, source: l.mode === 'relative' ? l.source : 'position', stops: l.stops.map((s) => [s.pos, s.color.toUpperCase()]) };
}

/** Pruefung aller LED-Angaben in der Konfiguration (fehlende Felder sind erlaubt). */
export function validateLedConfig(c: Config): string[] {
  const e: string[] = [];
  if (c.display.fader_led) validateLed(c.display.fader_led).forEach((m) => e.push(`Standard-LED: ${m}`));
  for (const g of c.groups) {
    if (g.fader_led) validateLed(g.fader_led).forEach((m) => e.push(`Gruppe „${g.name || g.id}“ LED: ${m}`));
    g.slots.forEach((s, i) => {
      if (s.fader_led) validateLed(s.fader_led).forEach((m) => e.push(`Gruppe „${g.name || g.id}“ Slot ${i + 1} LED: ${m}`));
    });
  }
  for (const t of c.led_templates ?? []) {
    if (!t.name.trim()) e.push('LED-Vorlage ohne Namen');
    validateLed(t.led).forEach((m) => e.push(`LED-Vorlage „${t.name}“: ${m}`));
  }
  return e;
}
