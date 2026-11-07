// Farben der Tasten und Leuchtelemente: reine Logik, gleiche Regeln wie `Engine::leds` (DECISIONS D34).
import type { Action, Config } from './api';

export type OffStyle = 'dimmed' | 'bright' | 'dark';
export type PreviewState = 'off' | 'on' | 'mixed' | 'blink';

export interface LightElement {
  on?: string;
  off?: string;
  mixed?: string;
  blink2?: string;
  knob?: string;
  off_style?: OffStyle;
  fixed?: 'off' | 'on';
}

export interface LightScheme {
  accent: string;
  muted: string;
  mixed: string;
  neutral: string;
  off_style: OffStyle;
}

export interface LightTemplate {
  scheme: LightScheme;
  elements: Record<string, LightElement>;
}

export interface Lighting extends LightTemplate {
  templates: Record<string, LightTemplate>;
}

export const DEFAULT_SCHEME: LightScheme = { accent: '#4C8DFF', muted: '#FF3B30', mixed: '#FF9F0A', neutral: '#8A8F98', off_style: 'dimmed' };

export const BUTTONS = [
  'Fader1Mute', 'Fader2Mute', 'Fader3Mute', 'Fader4Mute', 'Bleep', 'MicrophoneMute',
  'EffectSelect1', 'EffectSelect2', 'EffectSelect3', 'EffectSelect4', 'EffectSelect5', 'EffectSelect6',
  'EffectFx', 'EffectMegaphone', 'EffectRobot', 'EffectHardTune',
  'SamplerSelectA', 'SamplerSelectB', 'SamplerSelectC',
  'SamplerTopLeft', 'SamplerTopRight', 'SamplerBottomLeft', 'SamplerBottomRight', 'SamplerClear',
];

export const lightingOf = (c: Config): Lighting => c.lighting ?? { scheme: { ...DEFAULT_SCHEME }, elements: {}, templates: {} };

export type ElementKind = 'button' | 'encoder' | 'scribble' | 'logo' | 'fader';

export function kindOf(name: string): ElementKind {
  if (name === 'Logo') return 'logo';
  if (name.startsWith('Encoder')) return 'encoder';
  if (name.startsWith('Scribble')) return 'scribble';
  if (/^Fader\d$/.test(name)) return 'fader';
  return 'button';
}

export type Role = 'none' | 'mute' | 'group' | 'value' | 'other';

/** Was die Belegung für die Farben bedeutet. */
export function roleOf(a: Action | undefined): Role {
  if (!a || a.type === 'noop') return 'none';
  if (a.type === 'slot.mute.toggle' || a.type === 'slot.mute.set') return 'mute';
  if (a.type === 'group.select') return 'group';
  if (a.type === 'target') {
    const op = (a as unknown as { op?: { op?: string } }).op?.op;
    return op === 'mute' ? 'mute' : 'value';
  }
  return 'other';
}

/** Farben aus der Belegung, wenn das Element nichts überschreibt. */
export interface Defaults {
  /** Aktive Farbe einer Gruppentaste. */
  group?: string;
  /** Aus-Farbe einer Slot-Mute-Taste (Farbe des Slots). */
  slot?: string;
}

export function defaultColours(s: LightScheme, a: Action | undefined, d: Defaults = {}): { on: string; off: string } {
  switch (roleOf(a)) {
    case 'none': return { on: '#000000', off: '#000000' };
    case 'group': { const c = d.group ?? s.accent; return { on: c, off: c }; }
    case 'mute': return { on: s.muted, off: a?.type === 'target' ? s.accent : d.slot ?? s.neutral };
    case 'value': return { on: s.accent, off: s.accent };
    default: return { on: s.neutral, off: s.neutral };
  }
}

export interface Look {
  /** null = nichts leuchtet. */
  fill: string | null;
  dim: boolean;
  blink: boolean;
  blink2: string | null;
}

const DARK: Look = { fill: null, dim: false, blink: false, blink2: null };

/** Wie eine Taste im gewählten Zustand aussieht. */
export function buttonLook(l: Lighting, name: string, a: Action | undefined, state: PreviewState, d: Defaults = {}): Look {
  const el = l.elements[name] ?? {};
  const role = roleOf(a);
  if (role === 'none') return el.on && el.fixed !== 'off' ? { ...DARK, fill: el.on } : DARK;
  const def = defaultColours(l.scheme, a, d);
  const on = el.on ?? def.on;
  const off = el.off ?? def.off;
  if (state === 'blink') return { fill: on, dim: false, blink: true, blink2: el.blink2 ?? null };
  if (state === 'mixed' && role === 'mute') return { ...DARK, fill: el.mixed ?? l.scheme.mixed };
  if (state === 'on' || state === 'mixed') return { ...DARK, fill: on };
  switch (el.off_style ?? l.scheme.off_style) {
    case 'bright': return { ...DARK, fill: off };
    case 'dark': return DARK;
    default: return { ...DARK, fill: off, dim: true };
  }
}

/** Farbe eines Elements ohne Tastenzustand (Encoder: das Aktive). */
export function extraColour(l: Lighting, name: string): string | null {
  const el = l.elements[name];
  if (el?.on) return el.on;
  return kindOf(name) === 'scribble' ? null : l.scheme.accent;
}

/** Setzt oder löscht (undefined) ein Feld; ein leeres Element verschwindet ganz. */
export function setElementField<K extends keyof LightElement>(l: Lighting, name: string, field: K, value: LightElement[K] | undefined): void {
  const el = { ...(l.elements[name] ?? {}) };
  if (value === undefined) delete el[field];
  else el[field] = value;
  if (Object.keys(el).length === 0) delete l.elements[name];
  else l.elements[name] = el;
}

/** „Auf alle Tasten anwenden“: alle 24 Tasten bekommen die Einstellungen dieser Taste. */
export function applyToAllButtons(l: Lighting, from: string): void {
  const el = l.elements[from];
  for (const b of BUTTONS) {
    if (b === from) continue;
    if (el) l.elements[b] = { ...el };
    else delete l.elements[b];
  }
}

export function resetElements(l: Lighting): void {
  l.elements = {};
}

const copy = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

export function saveTemplate(l: Lighting, name: string): void {
  l.templates[name.trim()] = copy({ scheme: l.scheme, elements: l.elements });
}

export function loadTemplate(l: Lighting, name: string): void {
  const t = l.templates[name];
  if (!t) return;
  l.scheme = copy(t.scheme);
  l.elements = copy(t.elements);
}

export function deleteTemplate(l: Lighting, name: string): void {
  delete l.templates[name];
}

export function templateNameError(l: Lighting, name: string): string | null {
  const n = name.trim();
  if (!n) return 'Name fehlt';
  if ([...n].length > 40) return 'Höchstens 40 Zeichen';
  if (!(n in l.templates) && Object.keys(l.templates).length >= 50) return 'Höchstens 50 Vorlagen';
  return null;
}

/** Lesbare Schrift auf einer Farbe. */
export function readableOn(hex: string): string {
  const v = parseInt(hex.slice(1), 16);
  const lum = 0.299 * ((v >> 16) & 255) + 0.587 * ((v >> 8) & 255) + 0.114 * (v & 255);
  return lum > 140 ? '#000000' : '#FFFFFF';
}
