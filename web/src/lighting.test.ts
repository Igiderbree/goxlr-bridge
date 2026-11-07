import { describe, expect, it } from 'vitest';
import type { Action } from './api';
import {
  BUTTONS, DEFAULT_SCHEME, applyToAllButtons, buttonLook, deleteTemplate, extraColour, kindOf, loadTemplate, readableOn, roleOf,
  saveTemplate, setElementField, templateNameError, type Lighting,
} from './lighting';

const fresh = (): Lighting => ({ scheme: { ...DEFAULT_SCHEME }, elements: {}, templates: {} });
const slotMute = { type: 'slot.mute.toggle', slot: 0 } as unknown as Action;
const targetMute = { type: 'target', target: { kind: 'row', channel: 'Mic' }, op: { op: 'mute', mode: 'toggle' } } as unknown as Action;
const targetSet = { type: 'target', target: { kind: 'row', channel: 'Mic' }, op: { op: 'set', value: 1 } } as unknown as Action;

describe('Farben', () => {
  it('ordnet Elemente und Belegungen ein', () => {
    expect(BUTTONS).toHaveLength(24);
    expect(kindOf('Logo')).toBe('logo');
    expect(kindOf('EncoderPitch')).toBe('encoder');
    expect(kindOf('Scribble3')).toBe('scribble');
    expect(kindOf('Fader2')).toBe('fader');
    expect(kindOf('Fader2Mute')).toBe('button');
    expect(roleOf(undefined)).toBe('none');
    expect(roleOf(slotMute)).toBe('mute');
    expect(roleOf(targetMute)).toBe('mute');
    expect(roleOf(targetSet)).toBe('value');
  });

  it('zeigt ohne Einstellungen die bisherigen Farben', () => {
    const l = fresh();
    expect(buttonLook(l, 'Bleep', slotMute, 'on').fill).toBe('#FF3B30');
    expect(buttonLook(l, 'Bleep', slotMute, 'off', { slot: '#2EBD59' })).toMatchObject({ fill: '#2EBD59', dim: true });
    expect(buttonLook(l, 'Bleep', targetMute, 'mixed').fill).toBe('#FF9F0A');
    expect(buttonLook(l, 'Bleep', undefined, 'on').fill).toBeNull();
  });

  it('ändert die Farbe je Zustand, der Zustand bleibt Sache der Funktion', () => {
    const l = fresh();
    l.elements.Bleep = { on: '#112233', off: '#445566', mixed: '#778899', blink2: '#AABBCC' };
    expect(buttonLook(l, 'Bleep', targetMute, 'on').fill).toBe('#112233');
    expect(buttonLook(l, 'Bleep', targetMute, 'off').fill).toBe('#445566');
    expect(buttonLook(l, 'Bleep', targetMute, 'mixed').fill).toBe('#778899');
    expect(buttonLook(l, 'Bleep', targetMute, 'blink')).toMatchObject({ fill: '#112233', blink: true, blink2: '#AABBCC' });
  });

  it('beachtet den Aus-Stil, das Element schlägt das Schema', () => {
    const l = fresh();
    l.scheme.off_style = 'bright';
    expect(buttonLook(l, 'Bleep', targetSet, 'off').dim).toBe(false);
    l.elements.Bleep = { off_style: 'dark' };
    expect(buttonLook(l, 'Bleep', targetSet, 'off').fill).toBeNull();
  });

  it('lässt Tasten ohne Belegung statisch leuchten oder aus', () => {
    const l = fresh();
    l.elements.Bleep = { on: '#ABCDEF' };
    expect(buttonLook(l, 'Bleep', undefined, 'off').fill).toBe('#ABCDEF');
    l.elements.Bleep = { on: '#ABCDEF', fixed: 'off' };
    expect(buttonLook(l, 'Bleep', undefined, 'on').fill).toBeNull();
  });

  it('entfernt leere Elemente und überträgt auf alle Tasten', () => {
    const l = fresh();
    setElementField(l, 'Bleep', 'on', '#112233');
    setElementField(l, 'Bleep', 'on', undefined);
    expect(l.elements.Bleep).toBeUndefined();
    setElementField(l, 'Bleep', 'on', '#112233');
    l.elements.Logo = { on: '#000001' };
    applyToAllButtons(l, 'Bleep');
    expect(l.elements.MicrophoneMute).toEqual({ on: '#112233' });
    expect(l.elements.Logo).toEqual({ on: '#000001' });
    l.elements.MicrophoneMute!.on = '#FFFFFF';
    expect(l.elements.Bleep!.on).toBe('#112233');
  });

  it('nutzt das Schema für Logo und Encoder, Scribbles behalten die Slotfarbe', () => {
    const l = fresh();
    expect(extraColour(l, 'Logo')).toBe('#4C8DFF');
    expect(extraColour(l, 'Scribble1')).toBeNull();
    l.elements.Scribble1 = { on: '#123456' };
    expect(extraColour(l, 'Scribble1')).toBe('#123456');
  });

  it('speichert Vorlagen als Kopie und lädt sie wieder', () => {
    const l = fresh();
    l.elements.Bleep = { on: '#111111' };
    expect(templateNameError(l, '  ')).toBeTruthy();
    expect(templateNameError(l, 'Abend')).toBeNull();
    saveTemplate(l, ' Abend ');
    l.elements.Bleep!.on = '#222222';
    l.scheme.muted = '#000000';
    expect(l.templates.Abend!.elements.Bleep!.on).toBe('#111111');
    loadTemplate(l, 'Abend');
    expect(l.elements.Bleep!.on).toBe('#111111');
    expect(l.scheme.muted).toBe('#FF3B30');
    deleteTemplate(l, 'Abend');
    expect(l.templates.Abend).toBeUndefined();
  });

  it('wählt lesbare Schrift', () => {
    expect(readableOn('#FFFFFF')).toBe('#000000');
    expect(readableOn('#000000')).toBe('#FFFFFF');
  });
});
