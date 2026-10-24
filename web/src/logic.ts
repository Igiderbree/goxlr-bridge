// Reine Logik ohne UI: Kurven, Validierung, Warnungen.
import type { Config, Curve, Group, Slot } from './api';
import { validateLedConfig } from './ledlogic';

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Kurve auswerten: x (0..1) -> y (0..1). Gleiche Semantik wie API.md. */
export function evalCurve(curve: Curve, x: number): number {
  const xc = clamp(x, 0, 1);
  switch (curve.type) {
    case 'linear':
      return xc;
    case 'log': {
      // Audio-Taper wie in der Bridge (Curve::Log): unterhalb der Linearen, am Ende steil
      const k = curve.k > 0 ? curve.k : 2;
      return (Math.pow(10, k * xc) - 1) / (Math.pow(10, k) - 1);
    }
    case 'points': {
      const p = curve.points;
      if (p.length === 0) return xc;
      const first = p[0]!;
      if (xc <= first[0]) return first[1];
      for (let i = 1; i < p.length; i++) {
        const [x0, y0] = p[i - 1]!;
        const [x1, y1] = p[i]!;
        if (xc <= x1) return x1 === x0 ? y1 : y0 + ((xc - x0) / (x1 - x0)) * (y1 - y0);
      }
      return p[p.length - 1]![1];
    }
  }
}

/** Slot-Pegel für Fader-Position x (0..1): min + y*(max-min). */
export function slotLevel(slot: Pick<Slot, 'curve' | 'min' | 'max'>, x: number): number {
  return slot.min + evalCurve(slot.curve, x) * (slot.max - slot.min);
}

/** Stützpunkte prüfen; liefert Fehlertexte (leer = gültig). */
export function validatePoints(points: [number, number][]): string[] {
  const e: string[] = [];
  if (points.length < 2) return ['Mindestens zwei Stützpunkte erforderlich'];
  if (points.some(([x, y]) => !(x >= 0 && x <= 1 && y >= 0 && y <= 1))) e.push('Werte müssen zwischen 0 und 1 liegen');
  if (points[0]![0] !== 0) e.push('Der erste Punkt muss bei x = 0 liegen');
  if (points[points.length - 1]![0] !== 1) e.push('Der letzte Punkt muss bei x = 1 liegen');
  for (let i = 1; i < points.length; i++) {
    if (!(points[i]![0] > points[i - 1]![0])) {
      e.push('x muss aufsteigend sein');
      break;
    }
  }
  for (let i = 1; i < points.length; i++) {
    if (points[i]![1] < points[i - 1]![1]) {
      e.push('y darf nicht fallen');
      break;
    }
  }
  return e;
}

/** Punkt verschieben und dabei die Reihenfolge-Regeln einhalten. */
export function movePoint(points: [number, number][], i: number, x: number, y: number): [number, number][] {
  const out = points.map((p) => [...p] as [number, number]);
  const last = out.length - 1;
  const eps = 0.005;
  const nx = i === 0 ? 0 : i === last ? 1 : clamp(x, out[i - 1]![0] + eps, out[i + 1]![0] - eps);
  const lo = i > 0 ? out[i - 1]![1] : 0;
  const hi = i < last ? out[i + 1]![1] : 1;
  out[i] = [round(nx), round(clamp(y, lo, hi))];
  return out;
}

/** Punkt bei x einfügen (y auf der bestehenden Kurve). */
export function insertPoint(points: [number, number][], x: number): [number, number][] {
  const xc = clamp(x, 0.01, 0.99);
  const y = evalCurve({ type: 'points', points }, xc);
  const out = [...points.map((p) => [...p] as [number, number]), [round(xc), round(y)] as [number, number]];
  out.sort((a, b) => a[0] - b[0]);
  return out;
}

export const round = (v: number, d = 3) => Math.round(v * 10 ** d) / 10 ** d;

/** Ausgangspunkte für den Stützpunkt-Editor aus einer bestehenden Kurve. */
export function seedPoints(curve: Curve): [number, number][] {
  if (curve.type === 'points') return curve.points.map((p) => [...p] as [number, number]);
  return [0, 0.25, 0.5, 0.75, 1].map((x) => [x, round(evalCurve(curve, x))] as [number, number]);
}

const HEX = /^#[0-9a-fA-F]{6}$/;
export const isColor = (c: string) => HEX.test(c);

export function validateSlot(s: Slot): string[] {
  const e: string[] = [];
  if (s.color != null && !isColor(s.color)) e.push('Farbe muss #RRGGBB sein');
  if (!(s.min >= 0 && s.max <= 1 && s.min <= s.max)) e.push('Min/Max: 0 ≤ Min ≤ Max ≤ 1');
  if (s.curve.type === 'log' && !(s.curve.k > 0)) e.push('Kurve: k muss größer als 0 sein');
  if (s.curve.type === 'points') e.push(...validatePoints(s.curve.points).map((m) => `Kurve: ${m}`));
  return e;
}

export function validateGroup(g: Group, all: Group[]): string[] {
  const e: string[] = [];
  if (!g.name.trim()) e.push('Name darf nicht leer sein');
  if (g.kind === 'mix' && !g.mix) e.push('Bei Typ „Mix“ muss ein Mix gewählt sein');
  if (g.kind === 'channel' && !g.channel) e.push('Bei Typ „Kanal“ muss ein Kanal gewählt sein');
  if (g.alt && g.alt === g.id) e.push('„Alt“ darf nicht auf die Gruppe selbst zeigen');
  if (g.alt && !all.some((x) => x.id === g.alt)) e.push('„Alt“ verweist auf eine unbekannte Gruppe');
  if (g.color != null && !isColor(g.color)) e.push('Gruppenfarbe muss #RRGGBB sein');
  if (g.slots.length !== 4) e.push('Genau 4 Slots erforderlich');
  g.slots.forEach((s, i) => validateSlot(s).forEach((m) => e.push(`Slot ${i + 1}: ${m}`)));
  return e;
}

/** Lokale Prüfung vor dem Speichern (der Server prüft zusätzlich). */
export function validateConfig(c: Config): string[] {
  const e: string[] = [];
  if (c.groups.length === 0) e.push('Mindestens eine Gruppe erforderlich');
  const ids = new Set<string>();
  for (const g of c.groups) {
    if (ids.has(g.id)) e.push(`Doppelte Gruppen-ID ${g.id}`);
    ids.add(g.id);
    validateGroup(g, c.groups).forEach((m) => e.push(`Gruppe „${g.name || g.id}“: ${m}`));
  }
  if (!ids.has(c.active_group)) e.push('Aktive Gruppe existiert nicht');
  if (!(c.device.mic.gain >= 0 && c.device.mic.gain <= 72)) e.push('Gain muss zwischen 0 und 72 liegen');
  if (!(c.display.brightness >= 0 && c.display.brightness <= 100)) e.push('Helligkeit muss zwischen 0 und 100 liegen');
  for (const [k, v] of Object.entries(c.device.volumes)) {
    if (!(v >= 0 && v <= 255)) e.push(`Pegel „${k}“ muss zwischen 0 und 255 liegen`);
  }
  for (const [name, a] of Object.entries(c.buttons)) {
    if (a.type === 'group.select' && !ids.has(String(a.id))) e.push(`Taste ${name}: Gruppe „${String(a.id)}“ existiert nicht`);
  }
  for (const [name, enc] of Object.entries(c.encoders)) {
    for (const dir of ['cw', 'ccw'] as const) {
      const a = enc[dir];
      if (a.type === 'group.select' && !ids.has(String(a.id))) e.push(`Encoder ${name} (${dir}): Gruppe „${String(a.id)}“ existiert nicht`);
    }
  }
  e.push(...validateLedConfig(c));
  return e;
}

export const GAIN_JUMP_DB = 6;

/** Warnungen, die vor dem Speichern bestätigt werden müssen. */
export function levelWarnings(saved: Config, draft: Config): string[] {
  const w: string[] = [];
  const dg = draft.device.mic.gain - saved.device.mic.gain;
  if (dg > GAIN_JUMP_DB) {
    w.push(`Mikrofon-Gain steigt um ${round(dg, 1)} dB (von ${saved.device.mic.gain} auf ${draft.device.mic.gain}). Das kann zu einem hörbaren Pegelsprung führen.`);
  }
  const hs = saved.device.volumes['headphones'] ?? 0;
  const hd = draft.device.volumes['headphones'] ?? 0;
  if (hd > hs) w.push(`Kopfhörerpegel steigt von ${hs} auf ${hd} (0 bis 255). Bitte Kopfhörer vorher abnehmen oder prüfen.`);
  for (const w2 of ioWarnings(saved, draft)) w.push(w2);
  const dt = draft.monitoring.trim_db - saved.monitoring.trim_db;
  if (dt > TRIM_JUMP_DB) {
    w.push(`Der Trim des Direct Monitorings steigt um ${round(dt, 1)} dB (auf ${draft.monitoring.trim_db} dB). Das kann zu einem hörbaren Pegelsprung im Kopfhörer führen.`);
  }
  return w;
}

export const TRIM_JUMP_DB = 3;

/** Ab dieser Erhöhung (Schritte 0..255) gilt ein Pegel von Line In, Console oder Line Out als Sprung. */
export const IO_JUMP = 24;

const IO_NAMES = { line_in: 'Line In', console: 'Console', line_out: 'Line Out' } as const;

/** Wirksamer Pegel (0 = aus) eines io-Eintrags. */
export function ioLevel(c: Config, k: keyof typeof IO_NAMES): number {
  const io = c.device.io;
  if (!io) return 0;
  if (k === 'line_out') return io.line_out.mode === 'headphones' ? io.line_out.volume : 0;
  return io[k].enabled ? io[k].volume : 0;
}

/** Sprünge bei Line In, Console, Line Out (Einschalten zählt als Sprung von 0). */
export function ioWarnings(saved: Config, draft: Config): string[] {
  const w: string[] = [];
  for (const k of Object.keys(IO_NAMES) as (keyof typeof IO_NAMES)[]) {
    const a = ioLevel(saved, k);
    const b = ioLevel(draft, k);
    if (b - a > IO_JUMP) w.push(`${IO_NAMES[k]}: Pegel steigt von ${a} auf ${b} (0 bis 255). Das kann zu einem hörbaren Sprung führen.`);
  }
  return w;
}

/** Mic-Monitor-Pegel (0..255) für einen Wave-Link-Pegel: Kurve, dann Trim (gleiche Formel wie die Bridge). */
export function monitorVolume(curve: Curve, trimDb: number, level: number): number {
  const y = evalCurve(curve, Math.min(1, Math.max(0, level)));
  return Math.min(255, Math.max(0, Math.round(255 * y * Math.pow(10, trimDb / 20))));
}

/** Nächste freie Gruppen-ID (g1, g2, ...). */
export function nextGroupId(groups: Group[]): string {
  const used = new Set(groups.map((g) => g.id));
  for (let i = 1; ; i++) if (!used.has(`g${i}`)) return `g${i}`;
}

export function emptySlot(): Slot {
  return { name: null, channel: null, mix: null, color: null, curve: { type: 'linear' }, min: 0, max: 1, fader_led: null };
}

export function newGroup(id: string): Group {
  return {
    id, name: 'Neue Gruppe', kind: 'mix', channel: null, mix: null, alt: null, color: null, fader_led: null,
    slots: [emptySlot(), emptySlot(), emptySlot(), emptySlot()],
  };
}

/** Bewegt Element i um d Positionen (-1 hoch, +1 runter). */
export function moveItem<T>(arr: T[], i: number, d: number): T[] {
  const j = i + d;
  if (j < 0 || j >= arr.length) return arr;
  const out = [...arr];
  const [it] = out.splice(i, 1);
  out.splice(j, 0, it as T);
  return out;
}
