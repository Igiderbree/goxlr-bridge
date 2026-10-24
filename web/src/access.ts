// Reine Logik zu Sitzung, Rollen und Netzwerkzugriff (ohne DOM, gut testbar).

export type Role = 'admin' | 'viewer';

export interface Session {
  authenticated: boolean;
  role?: Role;
  local: boolean;
  csrf?: string;
}

/** Nur schreibende Methoden brauchen den CSRF-Header (API.md, Netzwerkzugriff). */
export function isWriteMethod(method: string): boolean {
  return ['POST', 'PUT', 'DELETE', 'PATCH'].includes(method.toUpperCase());
}

/** Header einer Anfrage; `X-CSRF-Token` nur bei schreibenden Methoden und vorhandenem Token. */
export function requestHeaders(method: string, hasBody: boolean, csrf: string | null | undefined): Record<string, string> {
  const h: Record<string, string> = {};
  if (hasBody) h['Content-Type'] = 'application/json';
  if (csrf && isWriteMethod(method)) h['X-CSRF-Token'] = csrf;
  return h;
}

/** Sichtbare Ansicht: Laden, Anmeldung oder die eigentliche Oberfläche. */
export type Gate = 'loading' | 'login' | 'app';
export function gate(session: Session | null): Gate {
  if (!session) return 'loading';
  if (session.local || session.authenticated) return 'app';
  return 'login';
}

/** Darf die Sitzung ändern? Lokal immer, im Netz nur als Administrator. */
export function canWrite(session: Session | null): boolean {
  if (!session) return false;
  if (session.local) return true;
  return session.authenticated && session.role === 'admin';
}

export const isViewer = (s: Session | null) => !!s && !s.local && s.authenticated && s.role === 'viewer';
export const isNetSession = (s: Session | null) => !!s && !s.local && s.authenticated;

/** Seiten, die nur am PC (Loopback) erreichbar sind; aus dem Netz liefert die API 403. */
export const LOCAL_ONLY_ROUTES: readonly string[] = ['streamdeck', 'system'];
export const isLocalOnlyRoute = (id: string) => LOCAL_ONLY_ROUTES.includes(id);

export function visibleRoutes<T extends { id: string }>(routes: readonly T[], session: Session | null): T[] {
  if (!session || session.local) return [...routes];
  return routes.filter((r) => !isLocalOnlyRoute(r.id));
}

/** Zielroute: nicht erlaubte Seiten werden im Netz-Modus durch die Übersicht ersetzt. */
export function routeAllowed(id: string, session: Session | null): boolean {
  return !isLocalOnlyRoute(id) || !session || session.local;
}

/** Sperrzeit lesbar: „45 Sekunden“, „3 Minuten“. */
export function lockText(seconds: number): string {
  const s = Math.max(1, Math.ceil(seconds));
  if (s < 90) return `${s} Sekunde${s === 1 ? '' : 'n'}`;
  const m = Math.ceil(s / 60);
  return `${m} Minuten`;
}

/** Meldung bei fehlgeschlagener Anmeldung. */
export function loginErrorMessage(status: number, retryAfter?: number | null): string {
  if (status === 401) return 'Passwort falsch';
  if (status === 429) {
    return retryAfter && retryAfter > 0
      ? `Zu viele Fehlversuche, bitte in ${lockText(retryAfter)} erneut versuchen`
      : 'Zu viele Fehlversuche, bitte später erneut versuchen';
  }
  if (status === 0) return 'Bridge nicht erreichbar';
  if (status === 403) return 'Zugriff abgelehnt (Adresse oder Herkunft nicht erlaubt)';
  return `Anmeldung fehlgeschlagen (Fehler ${status})`;
}

export const MIN_PASSWORD = 10;
export const MAX_PASSWORD = 256;

/** Lokale Prüfung eines neuen Passworts (Länge in Zeichen, nicht Bytes). */
export function validatePassword(pw: string, confirm?: string): string[] {
  const e: string[] = [];
  const n = [...pw].length;
  if (n < MIN_PASSWORD) e.push(`Das Passwort braucht mindestens ${MIN_PASSWORD} Zeichen (aktuell ${n})`);
  if (pw.length > MAX_PASSWORD) e.push(`Das Passwort darf höchstens ${MAX_PASSWORD} Zeichen haben`);
  if (confirm !== undefined && pw !== confirm) e.push('Die beiden Eingaben stimmen nicht überein');
  return e;
}

export interface NetworkSession {
  short: string;
  role: Role;
  created: string;
  idle_seconds: number;
  ip: string;
  agent: string;
}

/** Alter einer Inaktivität: „vor 5 Min.“ */
export function formatIdle(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) return 'gerade aktiv';
  if (s < 3600) return `inaktiv seit ${Math.floor(s / 60)} Min.`;
  if (s < 86400) return `inaktiv seit ${Math.floor(s / 3600)} Std.`;
  return `inaktiv seit ${Math.floor(s / 86400)} Tg.`;
}

export const roleLabel = (r: Role) => (r === 'admin' ? 'Administrator' : 'Nur Ansicht');

/** Hostnamen-Eingabe (eine pro Zeile oder mit Komma) zu normalisierter Liste. */
export function parseHosts(text: string): string[] {
  const out: string[] = [];
  for (const part of text.split(/[\n,;]+/)) {
    const h = part.trim().toLowerCase();
    if (h && !out.includes(h)) out.push(h);
  }
  return out;
}

/** Einschalten ist erst mit gesetztem Administrator-Passwort möglich. */
export function canEnableNetwork(passwordSet: boolean): boolean {
  return passwordSet;
}

export function validatePort(p: number): string | null {
  return Number.isInteger(p) && p >= 1024 && p <= 65535 ? null : 'Port: Zahl von 1024 bis 65535 erwartet';
}
