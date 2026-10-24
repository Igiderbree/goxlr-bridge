import { describe, expect, it } from 'vitest';
import {
  canEnableNetwork, canWrite, formatIdle, gate, isLocalOnlyRoute, isViewer, isWriteMethod, lockText, loginErrorMessage,
  parseHosts, requestHeaders, roleLabel, routeAllowed, validatePassword, validatePort, visibleRoutes, type Session,
} from './access';

const local: Session = { authenticated: true, role: 'admin', local: true, csrf: '' };
const admin: Session = { authenticated: true, role: 'admin', local: false, csrf: 'tok' };
const viewer: Session = { authenticated: true, role: 'viewer', local: false, csrf: 'tok' };
const anon: Session = { authenticated: false, local: false };

describe('CSRF-Header', () => {
  it('nur bei schreibenden Methoden', () => {
    expect(requestHeaders('GET', false, 'tok')).toEqual({});
    expect(requestHeaders('POST', true, 'tok')).toEqual({ 'Content-Type': 'application/json', 'X-CSRF-Token': 'tok' });
    expect(requestHeaders('put', true, 'tok')['X-CSRF-Token']).toBe('tok');
    expect(requestHeaders('DELETE', false, 'tok')).toEqual({ 'X-CSRF-Token': 'tok' });
    expect(requestHeaders('POST', false, 'tok')).toEqual({ 'X-CSRF-Token': 'tok' });
  });
  it('lokal ohne Token kein Header', () => {
    expect(requestHeaders('POST', true, '')).toEqual({ 'Content-Type': 'application/json' });
    expect(requestHeaders('POST', true, null)['X-CSRF-Token']).toBeUndefined();
    expect(isWriteMethod('GET')).toBe(false);
  });
});

describe('Sitzung und Rollen', () => {
  it('Ansicht je nach Sitzung', () => {
    expect(gate(null)).toBe('loading');
    expect(gate(local)).toBe('app');
    expect(gate(anon)).toBe('login');
    expect(gate(admin)).toBe('app');
  });
  it('Schreibrecht', () => {
    expect(canWrite(local)).toBe(true);
    expect(canWrite(admin)).toBe(true);
    expect(canWrite(viewer)).toBe(false);
    expect(canWrite(anon)).toBe(false);
    expect(canWrite(null)).toBe(false);
    expect(isViewer(viewer)).toBe(true);
    expect(isViewer(local)).toBe(false);
  });
  it('Nur-lokal-Seiten sind im Netz ausgeblendet', () => {
    const routes = [{ id: 'uebersicht' }, { id: 'geraet' }, { id: 'streamdeck' }, { id: 'system' }];
    expect(visibleRoutes(routes, local).map((r) => r.id)).toEqual(['uebersicht', 'geraet', 'streamdeck', 'system']);
    expect(visibleRoutes(routes, admin).map((r) => r.id)).toEqual(['uebersicht', 'geraet']);
    expect(visibleRoutes(routes, viewer).map((r) => r.id)).toEqual(['uebersicht', 'geraet']);
    expect(isLocalOnlyRoute('system')).toBe(true);
    expect(routeAllowed('system', admin)).toBe(false);
    expect(routeAllowed('system', local)).toBe(true);
    expect(routeAllowed('uebersicht', viewer)).toBe(true);
  });
  it('Rollenname', () => {
    expect(roleLabel('admin')).toBe('Administrator');
    expect(roleLabel('viewer')).toBe('Nur Ansicht');
  });
});

describe('Anmeldefehler', () => {
  it('401 und 429', () => {
    expect(loginErrorMessage(401)).toBe('Passwort falsch');
    expect(loginErrorMessage(429, 45)).toBe('Zu viele Fehlversuche, bitte in 45 Sekunden erneut versuchen');
    expect(loginErrorMessage(429, 900)).toBe('Zu viele Fehlversuche, bitte in 15 Minuten erneut versuchen');
    expect(loginErrorMessage(429)).toContain('später');
    expect(loginErrorMessage(0)).toBe('Bridge nicht erreichbar');
    expect(loginErrorMessage(500)).toContain('500');
  });
  it('Sperrzeit-Text', () => {
    expect(lockText(1)).toBe('1 Sekunde');
    expect(lockText(0)).toBe('1 Sekunde');
    expect(lockText(89)).toBe('89 Sekunden');
    expect(lockText(91)).toBe('2 Minuten');
    expect(lockText(754)).toBe('13 Minuten');
  });
});

describe('Passwort', () => {
  it('Mindestlänge 10 Zeichen', () => {
    expect(validatePassword('kurz')[0]).toContain('mindestens 10');
    expect(validatePassword('123456789')).toHaveLength(1);
    expect(validatePassword('1234567890')).toEqual([]);
  });
  it('zählt Zeichen, nicht Bytes', () => {
    expect(validatePassword('äöüäöüäöüä')).toEqual([]);
  });
  it('Wiederholung muss passen', () => {
    expect(validatePassword('1234567890', 'x')).toEqual(['Die beiden Eingaben stimmen nicht überein']);
    expect(validatePassword('1234567890', '1234567890')).toEqual([]);
  });
});

describe('Netzwerk-Eingaben', () => {
  it('Hostnamen', () => {
    expect(parseHosts('Goxlr.fritz.box\n goxlr.lan, ;goxlr.lan\n\n')).toEqual(['goxlr.fritz.box', 'goxlr.lan']);
    expect(parseHosts('')).toEqual([]);
  });
  it('Einschalten nur mit Passwort', () => {
    expect(canEnableNetwork(false)).toBe(false);
    expect(canEnableNetwork(true)).toBe(true);
  });
  it('Port', () => {
    expect(validatePort(47801)).toBeNull();
    expect(validatePort(80)).not.toBeNull();
    expect(validatePort(70000)).not.toBeNull();
    expect(validatePort(NaN)).not.toBeNull();
  });
  it('Inaktivität', () => {
    expect(formatIdle(5)).toBe('gerade aktiv');
    expect(formatIdle(300)).toBe('inaktiv seit 5 Min.');
    expect(formatIdle(7300)).toBe('inaktiv seit 2 Std.');
    expect(formatIdle(200000)).toBe('inaktiv seit 2 Tg.');
  });
});
