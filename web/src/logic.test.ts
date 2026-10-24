import { describe, expect, it } from 'vitest';
import type { Config } from './api';
import { evalCurve, insertPoint, ioLevel, ioWarnings, levelWarnings, monitorVolume, movePoint, moveItem, newGroup, slotLevel, validateConfig, validatePoints } from './logic';

describe('Kurven', () => {
  it('linear und log halten die Endpunkte', () => {
    for (const c of [{ type: 'linear' }, { type: 'log', k: 2 }] as const) {
      expect(evalCurve(c, 0)).toBeCloseTo(0);
      expect(evalCurve(c, 1)).toBeCloseTo(1);
    }
    // Audio-Taper wie in der Bridge: in der Mitte unter der Linearen (Rust: 0.5 -> ca. 0.09)
    expect(evalCurve({ type: 'log', k: 2 }, 0.5)).toBeLessThan(0.5);
    expect(evalCurve({ type: 'log', k: 2 }, 0.5)).toBeCloseTo(9 / 99, 5);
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
    device: {
      mic: { type: 'dynamic', gain: 40 }, routing: {}, volumes: { headphones: 100 }, faders: [], neutral_effects: true,
      io: { line_in: { enabled: false, volume: 192, monitor: false }, console: { enabled: false, volume: 192, monitor: false }, line_out: { mode: 'off', volume: 0, mic_monitor: false } },
    },
    monitoring: { mic_channel: 'Chat Mic', monitor_mix: 'Personal Mix', mode: 'wavelink', trim_db: 0, curve: { type: 'linear' }, saved_muted: null, user_mute: false },
    display: { brightness: 50, scribble: 'name', fader_led: { style: 'gradient', mode: 'static', source: 'position', stops: [] }, fader_led_swap: false },
    led_templates: [], groups: [g], active_group: 'g1', buttons: {}, encoders: {},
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

describe('monitoring', () => {
  it('computes the same Mic Monitor volume as the bridge (curve, then trim)', () => {
    expect(monitorVolume({ type: 'linear' }, 0, 1)).toBe(255);
    expect(monitorVolume({ type: 'linear' }, 0, 0.5)).toBe(128);
    expect(monitorVolume({ type: 'linear' }, -6, 1)).toBe(128);
    expect(monitorVolume({ type: 'linear' }, 12, 0.5)).toBe(255);
    expect(monitorVolume({ type: 'log', k: 2 }, 0, 0.5)).toBeLessThan(64);
  });

  it('warns when the trim rises by more than 3 dB, not otherwise', () => {
    const saved = cfg();
    const louder = cfg();
    louder.monitoring.trim_db = 5;
    expect(levelWarnings(saved, louder).some((w) => w.includes('Trim'))).toBe(true);
    const slightly = cfg();
    slightly.monitoring.trim_db = 2;
    expect(levelWarnings(saved, slightly)).toHaveLength(0);
    const quieter = cfg();
    quieter.monitoring.trim_db = -10;
    expect(levelWarnings(saved, quieter)).toHaveLength(0);
  });
});

describe('Line In, Console, Line Out: Sprünge', () => {
  it('Einschalten mit hohem Pegel und deutliche Erhöhungen müssen bestätigt werden', () => {
    const a = cfg();
    const b = structuredClone(a);
    b.device.io.line_in.enabled = true; // 0 -> 192
    expect(ioWarnings(a, b).some((w) => w.startsWith('Line In'))).toBe(true);
    const c = structuredClone(a);
    c.device.io.line_out.mode = 'headphones';
    c.device.io.line_out.volume = 20; // klein: kein Sprung
    expect(ioWarnings(a, c)).toEqual([]);
    c.device.io.line_out.volume = 60;
    expect(ioWarnings(a, c).some((w) => w.startsWith('Line Out'))).toBe(true);
    expect(levelWarnings(a, c).some((w) => w.startsWith('Line Out'))).toBe(true);
    // ausgeschaltet zählt als 0, egal welcher Wert eingestellt ist
    const d = structuredClone(a);
    d.device.io.console.volume = 255;
    expect(ioLevel(d, 'console')).toBe(0);
    expect(ioWarnings(a, d)).toEqual([]);
  });
});