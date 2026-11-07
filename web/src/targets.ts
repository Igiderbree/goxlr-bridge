// Ziel-Aktionen (`target`): Typen, Beschriftungen, Matrix-Auswahl und Vorlagen. Rein, getestet.
import type { Action, Matrix } from './api';

export type TargetSel =
  | { kind: 'cell'; channel: string; mix: string }
  | { kind: 'row'; channel: string }
  | { kind: 'column'; mix: string }
  | { kind: 'set'; cells: { channel: string; mix: string }[] };

export type MuteMode = 'on' | 'off' | 'toggle' | 'hold';
export type TargetOp =
  | { op: 'mute'; mode: MuteMode }
  | { op: 'set'; value: number }
  | { op: 'step'; delta: number }
  | { op: 'toggle2'; a: number; b: number };

export interface TargetAction extends Action {
  type: 'target';
  target: TargetSel;
  op: TargetOp;
  long_press_all?: boolean;
  direct_monitor?: boolean | null;
}

export const MUTE_LABEL: Record<MuteMode, string> = { on: 'stumm', off: 'laut', toggle: 'umschalten', hold: 'stumm solange gedrückt' };

export const pct = (v: number) => `${Math.round(v * 100)} %`;

export function describeTarget(t: TargetSel): string {
  switch (t.kind) {
    case 'cell': return `${t.channel} in ${t.mix}`;
    case 'row': return `${t.channel} (alle Mixe)`;
    case 'column': return `Mix ${t.mix}`;
    case 'set': return t.cells.length === 1 ? `${t.cells[0]!.channel} in ${t.cells[0]!.mix}` : `Zielgruppe (${t.cells.length} Zellen)`;
  }
}

export function describeOp(o: TargetOp): string {
  switch (o.op) {
    case 'mute': return `Stumm ${MUTE_LABEL[o.mode]}`;
    case 'set': return `auf ${pct(o.value)}`;
    case 'step': return `${o.delta > 0 ? '+' : ''}${Math.round(o.delta * 100)} % je Druck/Rastung`;
    case 'toggle2': return `wechseln ${pct(o.a)} ↔ ${pct(o.b)}`;
  }
}

export function describeAction(a: TargetAction): string {
  return `${describeTarget(a.target)}: ${describeOp(a.op)}${a.long_press_all ? ', lang drücken = überall stumm' : ''}`;
}

export function defaultOp(kind: TargetOp['op']): TargetOp {
  switch (kind) {
    case 'mute': return { op: 'mute', mode: 'toggle' };
    case 'set': return { op: 'set', value: 1 };
    case 'step': return { op: 'step', delta: 0.05 };
    case 'toggle2': return { op: 'toggle2', a: 1, b: 0.3 };
  }
}

/** Erstes sinnvolles Ziel aus der Wave-Link-Matrix (oder Platzhalter ohne Matrix). */
export function defaultTarget(m: Matrix | undefined): TargetSel {
  const ch = m?.channels[0];
  const mix = m?.mixes.find((x) => ch?.mixes.some((c) => c.id === x.id)) ?? m?.mixes[0];
  return ch && mix ? { kind: 'cell', channel: ch.name, mix: mix.name } : { kind: 'row', channel: '' };
}

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** Ist diese Zelle (Kanal × Mix) Teil des Ziels? Für die Hervorhebung in der Matrix. */
export function covers(t: TargetSel, channel: string, mix: string): boolean {
  switch (t.kind) {
    case 'cell': return same(t.channel, channel) && same(t.mix, mix);
    case 'row': return same(t.channel, channel);
    case 'column': return same(t.mix, mix);
    case 'set': return t.cells.some((c) => same(c.channel, channel) && same(c.mix, mix));
  }
}

/** Klick auf eine Zelle: Zelle wählen bzw. in der Zielgruppe an-/abwählen. */
export function clickCell(t: TargetSel, channel: string, mix: string): TargetSel {
  if (t.kind !== 'set') return { kind: 'cell', channel, mix };
  const has = t.cells.some((c) => same(c.channel, channel) && same(c.mix, mix));
  const cells = has ? t.cells.filter((c) => !(same(c.channel, channel) && same(c.mix, mix))) : [...t.cells, { channel, mix }];
  return { kind: 'set', cells };
}

/** Namen, die es in der aktuellen Matrix nicht (mehr) gibt. */
export function missingNames(t: TargetSel, m: Matrix | undefined): string[] {
  if (!m) return [];
  const ch = (n: string) => m.channels.some((c) => same(c.name, n));
  const mx = (n: string) => m.mixes.some((x) => same(x.name, n));
  const out: string[] = [];
  const need = (ok: boolean, n: string) => { if (!ok && n && !out.includes(n)) out.push(n); };
  switch (t.kind) {
    case 'cell': need(ch(t.channel), t.channel); need(mx(t.mix), t.mix); break;
    case 'row': need(ch(t.channel), t.channel); break;
    case 'column': need(mx(t.mix), t.mix); break;
    case 'set': t.cells.forEach((c) => { need(ch(c.channel), c.channel); need(mx(c.mix), c.mix); }); break;
  }
  return out;
}

export function validateTargetAction(a: TargetAction): string[] {
  const e: string[] = [];
  const t = a.target;
  if (t.kind === 'set' && (t.cells.length < 1 || t.cells.length > 32)) e.push('Zielgruppe: 1 bis 32 Zellen');
  if ((t.kind === 'cell' || t.kind === 'row') && !t.channel.trim()) e.push('Kanal wählen');
  if ((t.kind === 'cell' || t.kind === 'column') && !t.mix.trim()) e.push('Mix wählen');
  const u = (v: number) => v >= 0 && v <= 1;
  if (a.op.op === 'set' && !u(a.op.value)) e.push('Wert 0 bis 100 %');
  if (a.op.op === 'step' && (a.op.delta === 0 || Math.abs(a.op.delta) > 1)) e.push('Schritt -100 bis +100 %, nicht 0');
  if (a.op.op === 'toggle2' && (!u(a.op.a) || !u(a.op.b))) e.push('Werte 0 bis 100 %');
  return e;
}

/**
 * Vorlage „Mikrofon stumm (GoXLR-Verhalten)“, belegt in DECISIONS D31. `hold` (Standard wie im
 * Utility): stumm, solange gedrückt. `toggle`: kurz = umschalten beim Loslassen, 0,5 s halten =
 * überall stumm (LED blinkt), der nächste kurze Druck hebt alles auf. Im Modus Direct wird das
 * Direkt-Signal mitgeschaltet, wenn der ganze Kanal stumm wird.
 */
export function micMuteTemplate(micChannel: string, onlyMix?: string, mode: 'hold' | 'toggle' = 'hold'): TargetAction {
  return {
    type: 'target',
    target: onlyMix ? { kind: 'cell', channel: micChannel, mix: onlyMix } : { kind: 'row', channel: micChannel },
    op: { op: 'mute', mode },
    long_press_all: mode === 'toggle',
  };
}
