import { describe, expect, it } from 'vitest';
import type { Config } from './api';
import { evalCurve, insertPoint, levelWarnings, monitorLevel, monitorOn, movePoint, moveItem, newGroup, slotLevel, validateConfig, validatePoints } from './logic';

describe('Kurven', () => {
  it('linear und log halten die Endpunkte', () => {
    for (const c of [{ type: 'linear' }, { type: 'log', k: 2 }] as const) {
      expect(evalCurve(c, 0)).toBeCloseTo(0);
      expect(evalCurve(c, 1)).toBeCloseTo(1);
    }
    expect(evalCurve({ type: 'log', k: 2 }, 0.5)).toBeGreaterThan(0.5);
  });
  it('Stützpunkte werden interpoliert', () => {
    const c = { type: 'points', points: [[0, 0], [0.5, 0.2], [1, 1]] } as const;
    expect(evalCurve({ type: 'points', points: [...c.points.map((p) => [...p] as [number, number])] }, 0.25)).toBeCloseTo(0.1);
    expect(evalCurve({ type: 'points', points: [[0, 0], [1, 1]] }, 0.75)).toBeCloseTo(0.75);
  });
  it('Slot-Pegel nutzt min/max', () => {
    expect(slotLevel({ curve: { type: 'linear' }, min: 0.2, max: 0.6 }, 0.5)).toBeCloseTo(0.4);
  });
});

describe('Stützpunkte', () => {
  it('validiert Regeln aus API.md', () => {
    expect(validatePoints([[0, 0], [1, 1]])).toEqual([]);
    expect(validatePoints([[0.1, 0], [1, 1]]).length).toBeGreaterThan(0);
    expect(validatePoints([[0, 0], [0.5, 0.8], [0.7, 0.2], [1, 1]])).toContain('y darf nicht fallen');
    expect(validatePoints([[0, 0], [0.5, 0.5], [0.5, 0.6], [1, 1]])).toContain('x muss aufsteigend sein');
  });
  it('Verschieben erhält Gültigkeit', () => {
    const p: [number, number][] = [[0, 0], [0.5, 0.5], [1, 1]];
    const m = movePoint(p, 1, 2, -1);
    expect(validatePoints(m)).toEqual([]);
    expect(movePoint(p, 0, 0.4, 0.3)[0]![0]).toBe(0);
  });
  it('Einfügen sortiert', () => {
    const r = insertPoint([[0, 0], [1, 1]], 0.3);
    expect(r).toHaveLength(3);
    expect(validatePoints(r)).toEqual([]);
  });
});

function cfg(): Config {
  const g = newGroup('g1');
  g.mix = 'm';
  return {
    schema_version: 1, api: { port: 1, token: '***' }, wavelink: { port: null },
    timing: { touch_timeout_ms: 1, send_interval_ms: 1, motor_settle_ms: 1 },
    device: { mic: { type: 'dynamic', gain: 40 }, routing: {}, volumes: { headphones: 100 }, faders: [], neutral_effects: true },
    display: { brightness: 50, scribble: 'name' }, groups: [g], active_group: 'g1', buttons: {}, encoders: {},
  };
}

describe('Konfiguration', () => {
  it('gültige Konfiguration ohne Fehler', () => expect(validateConfig(cfg())).toEqual([]));
  it('findet Fehler', () => {
    const c = cfg();
    c.groups[0]!.kind = 'channel';
    c.active_group = 'x';
    c.buttons['Bleep'] = { type: 'group.select', id: 'nope' };
    expect(validateConfig(c).length).toBe(3);
  });
  it('warnt vor Pegelsprüngen', () => {
    const a = cfg();
    const b = cfg();
    b.device.mic.gain = 46;
    expect(levelWarnings(a, b)).toHaveLength(0);
    b.device.mic.gain = 47;
    b.device.volumes['headphones'] = 120;
    expect(levelWarnings(a, b)).toHaveLength(2);
  });
});

describe('Hilfen', () => {
  it('moveItem', () => {
    expect(moveItem([1, 2, 3], 0, 1)).toEqual([2, 1, 3]);
    expect(moveItem([1, 2, 3], 0, -1)).toEqual([1, 2, 3]);
  });
});

describe('direct monitoring', () => {
  const base = (): Config => {
    const c = cfg();
    c.device.routing = {};
    c.device.volumes['mic_monitor'] = 80;
    return c;
  };

  it('is off without the mic -> headphones route, whatever the level', () => {
    const c = base();
    expect(monitorOn(c)).toBe(false);
    expect(monitorLevel(c)).toBe(0);
  });

  it('warns when monitoring is switched on or gets louder, not when it gets quieter', () => {
    const saved = base();
    const on = base();
    on.device.routing['mic'] = ['headphones'];
    expect(levelWarnings(saved, on).some((w) => w.includes('Direct Monitoring'))).toBe(true);
    const louder = structuredClone(on);
    louder.device.volumes['mic_monitor'] = 200;
    expect(levelWarnings(on, louder).some((w) => w.includes('Direct Monitoring'))).toBe(true);
    const quieter = structuredClone(on);
    quieter.device.volumes['mic_monitor'] = 10;
    expect(levelWarnings(on, quieter)).toHaveLength(0);
  });
});