import { describe, expect, it } from 'vitest';
import type { Matrix } from './api';
import { clickCell, covers, defaultTarget, describeAction, micMuteTemplate, missingNames, validateTargetAction, type TargetAction } from './targets';

const m: Matrix = {
  channels: [
    { id: 'mic', name: 'Chat Mic', type: 'Hardware', level: 1, muted: false, mixes: [{ id: 'p', level: 1, muted: false }, { id: 's', level: 1, muted: false }] },
    { id: 'mus', name: 'Music', type: 'Software', level: 1, muted: false, mixes: [{ id: 'p', level: 1, muted: false }] },
  ],
  mixes: [{ id: 'p', name: 'Personal Mix', level: 1, muted: false }, { id: 's', name: 'Stream Mix', level: 1, muted: false }],
};

describe('Ziel-Aktionen', () => {
  it('Matrix: Zelle, Zeile, Spalte decken die richtigen Zellen ab (Namen ohne Groß/Klein)', () => {
    expect(covers({ kind: 'cell', channel: 'chat mic', mix: 'Stream Mix' }, 'Chat Mic', 'Stream Mix')).toBe(true);
    expect(covers({ kind: 'row', channel: 'Chat Mic' }, 'Chat Mic', 'Personal Mix')).toBe(true);
    expect(covers({ kind: 'column', mix: 'Stream Mix' }, 'Music', 'Stream Mix')).toBe(true);
    expect(covers({ kind: 'column', mix: 'Stream Mix' }, 'Music', 'Personal Mix')).toBe(false);
  });
  it('Klick in der Zielgruppe schaltet Zellen an und ab, sonst wählt er die Zelle', () => {
    let t = clickCell({ kind: 'set', cells: [] }, 'Chat Mic', 'Stream Mix');
    t = clickCell(t, 'Music', 'Personal Mix');
    expect(t).toEqual({ kind: 'set', cells: [{ channel: 'Chat Mic', mix: 'Stream Mix' }, { channel: 'Music', mix: 'Personal Mix' }] });
    expect(clickCell(t, 'chat mic', 'stream mix')).toEqual({ kind: 'set', cells: [{ channel: 'Music', mix: 'Personal Mix' }] });
    expect(clickCell({ kind: 'row', channel: 'x' }, 'Music', 'Personal Mix')).toEqual({ kind: 'cell', channel: 'Music', mix: 'Personal Mix' });
  });
  it('meldet Namen, die es in Wave Link nicht gibt, und prüft die Werte', () => {
    expect(missingNames({ kind: 'cell', channel: 'Game', mix: 'Stream Mix' }, m)).toEqual(['Game']);
    expect(missingNames({ kind: 'row', channel: 'Music' }, m)).toEqual([]);
    const a: TargetAction = { type: 'target', target: { kind: 'set', cells: [] }, op: { op: 'step', delta: 0 } };
    expect(validateTargetAction(a).length).toBe(2);
    expect(defaultTarget(m)).toEqual({ kind: 'cell', channel: 'Chat Mic', mix: 'Personal Mix' });
  });
  it('Vorlage Mikrofon stumm: überall bzw. nur ein Mix, lang drücken = überall', () => {
    const hold = micMuteTemplate('Chat Mic');
    expect(hold.target).toEqual({ kind: 'row', channel: 'Chat Mic' });
    expect(hold.op).toEqual({ op: 'mute', mode: 'hold' });
    expect(hold.long_press_all).toBe(false);
    const all = micMuteTemplate('Chat Mic', undefined, 'toggle');
    expect(all.long_press_all).toBe(true);
    expect(all.op).toEqual({ op: 'mute', mode: 'toggle' });
    expect(micMuteTemplate('Chat Mic', 'Stream Mix').target).toEqual({ kind: 'cell', channel: 'Chat Mic', mix: 'Stream Mix' });
    expect(describeAction(all)).toContain('lang drücken');
  });
});
