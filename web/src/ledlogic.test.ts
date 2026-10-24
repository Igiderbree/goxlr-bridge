import { describe, expect, it } from 'vitest';
import type { FaderLed, LedTemplate } from './api';
import {
  BUILTIN_TEMPLATES, addTemplate, applyTemplate, colourAt, defaultLed, ledColours, ledOrigin, quantise, removeTemplate,
  DEFAULT_METER, meterFill, previewValue, renameTemplate, validateMeter, resolveLed, segments, validateLed, validateStops,
} from './ledlogic';

const GYR = [{ pos: 0, color: '#00FF00' }, { pos: 0.5, color: '#FFFF00' }, { pos: 1, color: '#FF0000' }];

describe('Quantisierung und Farbe', () => {
  it('rundet auf Sechzehntel', () => {
    expect(quantise(0.5)).toBe(0.5);
    expect(quantise(0.51)).toBe(0.5);
    expect(quantise(0.04)).toBe(0.0625);
    expect(quantise(-1)).toBe(0);
    expect(quantise(2)).toBe(1);
  });
  it('Stützpunkte grün/gelb/rot', () => {
    expect(colourAt(GYR, 0)).toBe('#00FF00');
    expect(colourAt(GYR, 0.5)).toBe('#FFFF00');
    expect(colourAt(GYR, 1)).toBe('#FF0000');
    // v=0.25 -> Mittelwert aus Grün und Gelb (4/16 ist exakt)
    expect(colourAt(GYR, 0.25)).toBe('#80FF00');
    // v=0.76 -> 12/16 = 0.75 -> Mittelwert aus Gelb und Rot
    expect(colourAt(GYR, 0.76)).toBe('#FF8000');
  });
  it('vor dem ersten und nach dem letzten Punkt gilt dessen Farbe', () => {
    const s = [{ pos: 0.25, color: '#0000FF' }, { pos: 0.75, color: '#FF0000' }];
    expect(colourAt(s, 0)).toBe('#0000FF');
    expect(colourAt(s, 1)).toBe('#FF0000');
    expect(colourAt(s, 0.5)).toBe('#800080');
  });
});

describe('Stützpunkte prüfen', () => {
  it('leer ist gültig', () => expect(validateStops([])).toEqual([]));
  it('mindestens zwei, höchstens acht', () => {
    expect(validateStops([{ pos: 0, color: '#000000' }]).length).toBe(1);
    const many = Array.from({ length: 9 }, (_, i) => ({ pos: i / 10, color: '#000000' }));
    expect(validateStops(many).length).toBe(1);
  });
  it('streng aufsteigend und Hex', () => {
    expect(validateStops([{ pos: 0, color: '#000000' }, { pos: 0, color: '#FFFFFF' }])).toContain('Positionen müssen streng aufsteigend sein');
    expect(validateStops([{ pos: 0, color: 'red' }, { pos: 1, color: '#FFFFFF' }])).toContain('Farbe muss #RRGGBB sein');
    expect(validateStops([{ pos: 0, color: '#000000' }, { pos: 1.5, color: '#FFFFFF' }]).length).toBeGreaterThan(0);
    expect(validateStops(GYR)).toEqual([]);
  });
  it('validateLed meldet Stil und Modus', () => {
    expect(validateLed({ ...defaultLed(), style: 'x' as never }).length).toBe(1);
    expect(validateLed(defaultLed())).toEqual([]);
  });
});

describe('Vererbung', () => {
  const display: FaderLed = { ...defaultLed(), style: 'meter' };
  const group: FaderLed = { ...defaultLed(), style: 'gradient' };
  const slot: FaderLed = { ...defaultLed(), style: 'two_colour' };
  it('Slot vor Gruppe vor Standard', () => {
    expect(resolveLed(display, { fader_led: group }, { fader_led: slot }).style).toBe('two_colour');
    expect(resolveLed(display, { fader_led: group }, { fader_led: null }).style).toBe('gradient');
    expect(resolveLed(display, { fader_led: null }, {}).style).toBe('meter');
    expect(ledOrigin({ fader_led: group }, { fader_led: null })).toBe('group');
    expect(ledOrigin({ fader_led: null }, { fader_led: slot })).toBe('slot');
    expect(ledOrigin(null, null)).toBe('display');
  });
});

describe('Hardware-Farben', () => {
  it('statisch: erster und letzter Stützpunkt', () => {
    const led: FaderLed = { style: 'gradient', mode: 'static', source: 'position', stops: GYR };
    expect(ledColours(led, null, 0.3)).toEqual({ one: '#00FF00', two: '#FF0000' });
  });
  it('relativ: berechnete Farbe für beide', () => {
    const led: FaderLed = { style: 'two_colour', mode: 'relative', source: 'position', stops: GYR };
    expect(ledColours(led, null, 0.25)).toEqual({ one: '#80FF00', two: '#80FF00' });
  });
  it('ohne Stützpunkte: Basisfarbe oder Standardgrün', () => {
    expect(ledColours(defaultLed(), '#3b82f6', 1)).toEqual({ one: '#3B82F6', two: '#3B82F6' });
    expect(ledColours(defaultLed(), null, 1).one).toBe('#00FF00');
  });
});

describe('Segmente', () => {
  it('14 Segmente, leuchten bis zur Position', () => {
    const s = segments('gradient', '#000000', '#FFFFFF', 0.5);
    expect(s.length).toBe(14);
    expect(s.filter((x) => x.lit).length).toBe(7);
    expect(s[0]!.color).toBe('#000000');
    expect(s[13]!.color).toBe('#FFFFFF');
  });
  it('zwei Farben: untere Hälfte Farbe 1, obere Farbe 2', () => {
    const s = segments('two_colour', '#111111', '#EEEEEE', 1);
    expect(s.slice(0, 7).every((x) => x.color === '#111111')).toBe(true);
    expect(s.slice(7).every((x) => x.color === '#EEEEEE')).toBe(true);
    expect(segments('two_colour', '#111111', '#EEEEEE', 0).some((x) => x.lit)).toBe(false);
  });
});

describe('Vorlagen', () => {
  it('fertige Vorlagen sind gültig und kopieren beim Anwenden', () => {
    expect(BUILTIN_TEMPLATES.length).toBe(8);
    for (const t of BUILTIN_TEMPLATES) expect(validateLed(t.led)).toEqual([]);
    const t = BUILTIN_TEMPLATES[1]!;
    const copy = applyTemplate(t);
    copy.stops[0]!.color = '#123456';
    expect(t.led.stops[0]!.color).toBe('#00FF00');
  });
  it('eigene Vorlagen anlegen, umbenennen, löschen', () => {
    let list: LedTemplate[] = [];
    list = addTemplate(list, ' Eins ', defaultLed());
    list = addTemplate(list, 'Zwei', defaultLed());
    expect(list.map((t) => t.id)).toEqual(['t1', 't2']);
    expect(list[0]!.name).toBe('Eins');
    list = renameTemplate(list, 't1', 'Neu');
    expect(list[0]!.name).toBe('Neu');
    list = removeTemplate(list, 't1');
    expect(list.map((t) => t.id)).toEqual(['t2']);
    list = addTemplate(list, 'Drei', defaultLed());
    expect(list.map((t) => t.id)).toEqual(['t2', 't1']);
  });
});

describe('Pegelanzeige über Ersatzsignal', () => {
  it('Vorschau: Pegel-Stile zeigen bei laufender Simulation den Pegel nach dem Fader, sonst die Position', () => {
    expect(previewValue('gradient_meter', 255, 0.8, true)).toBeCloseTo(0.8);
    expect(previewValue('gradient_meter', 0, 0.8, true)).toBe(0); // Fader unten: kein Balken
    expect(previewValue('meter', 255, null, true)).toBe(0);
    expect(previewValue('gradient_meter', 128, 0.8, false)).toBeCloseTo(128 / 255); // Simulation aus: Position
    expect(previewValue('gradient', 128, 0.8, true)).toBeCloseTo(128 / 255); // kein Pegel-Stil: Position
  });
  it('Vorlagen „Aussteuerung“: Pegel-Stil, unten Grün, oben Rot bzw. einfarbig', () => {
    const gr = BUILTIN_TEMPLATES.find((t) => t.id === 'builtin-meter-gr')!;
    expect(gr.led.style).toBe('gradient_meter');
    expect(validateLed(gr.led)).toEqual([]);
    const c = ledColours(gr.led, '#123456', 0);
    expect(c).toEqual({ one: '#00FF00', two: '#FF0000' });
    const solid = BUILTIN_TEMPLATES.find((t) => t.id === 'builtin-meter-solid')!;
    expect(solid.led.style).toBe('gradient_meter');
    expect(ledColours(solid.led, '#123456', 0.7)).toEqual({ one: '#123456', two: '#123456' });
  });
});

describe('Ausschlag der Pegelanzeige', () => {
  it('gleiche Formel wie die Bridge: Empfindlichkeit, Anzeigebereich, nie über voll', () => {
    expect(meterFill(0.5, DEFAULT_METER)).toBeCloseTo(0.5);
    expect(meterFill(0.4, { ...DEFAULT_METER, gain_db: 12 })).toBeCloseTo(0.6);
    expect(meterFill(0.2, { ...DEFAULT_METER, floor_db: -36 })).toBe(0);
    expect(meterFill(0.7, { ...DEFAULT_METER, floor_db: -36 })).toBeCloseTo(0.5);
    expect(meterFill(1, { ...DEFAULT_METER, gain_db: 20 })).toBe(1);
    expect(meterFill(0, { ...DEFAULT_METER, gain_db: 20 })).toBe(0);
  });
  it('prüft die Grenzen', () => {
    expect(validateMeter(DEFAULT_METER)).toEqual([]);
    expect(validateMeter({ ...DEFAULT_METER, gain_db: 21 }).length).toBe(1);
    expect(validateMeter({ ...DEFAULT_METER, floor_db: -6 }).length).toBe(1);
    expect(validateMeter({ ...DEFAULT_METER, release_ms: 6000 }).length).toBe(1);
  });
  it('eine Vorlage behält den eingestellten Ausschlag', () => {
    const cur: FaderLed = { ...defaultLed(), meter: { gain_db: 6, floor_db: -48, release_ms: 300, hold_ms: 0 } };
    const tpl = BUILTIN_TEMPLATES.find((t) => t.id === 'builtin-meter-gr')!;
    expect(applyTemplate(tpl, cur).meter).toEqual(cur.meter);
    expect(applyTemplate(tpl, cur).style).toBe('gradient_meter');
    expect(applyTemplate(tpl).meter).toBeUndefined();
  });
  it('Vorschau nutzt die Füllung der Bridge, wenn vorhanden', () => {
    expect(previewValue('gradient_meter', 255, 0.9, true, 0.4)).toBeCloseTo(0.4);
    expect(previewValue('gradient_meter', 255, 0.9, true, null)).toBeCloseTo(0.9);
  });
});

