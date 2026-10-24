// Zentraler Zustand: Snapshot (WebSocket), gespeicherte Konfiguration, Entwurf, Logs.
import { useEffect, useState } from 'preact/hooks';
import { canWrite as sessionCanWrite, gate as sessionGate, type Session } from './access';
import { api, ApiError, errorLines, setCsrf, setUnauthorizedHandler, type ActionInfo, type Config, type LogEntry, type Snapshot, type WsMessage } from './api';
import { confirmDialog } from './components/Dialog';
import { levelWarnings, validateConfig } from './logic';

export type WsState = 'connecting' | 'open' | 'closed';

export interface State {
  snapshot: Snapshot | null;
  ws: WsState;
  everConnected: boolean;
  config: Config | null;
  draft: Config | null;
  configError: string | null;
  actions: ActionInfo[];
  logs: LogEntry[];
  externalChange: boolean;
  saving: boolean;
  saveErrors: string[];
  notice: string | null;
  /** null = noch nicht geladen. */
  session: Session | null;
  sessionError: string | null;
}

let state: State = {
  snapshot: null, ws: 'connecting', everConnected: false, config: null, draft: null, configError: null,
  actions: [], logs: [], externalChange: false, saving: false, saveErrors: [], notice: null,
  session: null, sessionError: null,
};
const listeners = new Set<() => void>();

function set(p: Partial<State>) {
  state = { ...state, ...p };
  listeners.forEach((l) => l());
}

export function useStore(): State {
  const [, force] = useState(0);
  useEffect(() => {
    const l = () => force((n) => n + 1);
    listeners.add(l);
    return () => void listeners.delete(l);
  }, []);
  return state;
}

export const getState = () => state;

/** Konfiguration, die in Formularen bearbeitet wird (Entwurf oder gespeicherter Stand). */
export const working = (s: State): Config | null => s.draft ?? s.config;
export const isDirty = (s: State) => s.draft !== null && JSON.stringify(s.draft) !== JSON.stringify(s.config);

/** Entwurf ändern: Funktion mutiert eine Kopie. */
export function edit(fn: (c: Config) => void) {
  if (!sessionCanWrite(state.session)) return;
  const base = state.draft ?? state.config;
  if (!base) return;
  const next = structuredClone(base);
  fn(next);
  set({ draft: next, saveErrors: [] });
}

export function discardDraft() {
  set({ draft: null, saveErrors: [], externalChange: false });
}

export function dismissExternalChange() {
  set({ externalChange: false });
}

export function dismissNotice() {
  set({ notice: null });
}

export function notify(text: string) {
  set({ notice: text });
  setTimeout(() => {
    if (state.notice === text) set({ notice: null });
  }, 4000);
}

export async function loadConfig(): Promise<void> {
  try {
    const config = await api.config();
    set({ config, configError: null, externalChange: false });
  } catch (e) {
    set({ configError: errorLines(e)[0] ?? 'Fehler' });
  }
}

async function loadStatic() {
  await loadConfig();
  try {
    set({ actions: await api.actions() });
  } catch {
    /* wird beim nächsten Verbindungsaufbau erneut versucht */
  }
  try {
    set({ logs: await api.logs(200) });
  } catch {
    /* ignorieren */
  }
}

/** Speichert den Entwurf (PUT /api/config) nach lokaler Prüfung und Bestätigung von Pegelsprüngen. */
export async function saveDraft(): Promise<boolean> {
  const { draft, config } = state;
  if (!draft || !config || !sessionCanWrite(state.session)) return false;
  const local = validateConfig(draft);
  if (local.length) {
    set({ saveErrors: local });
    return false;
  }
  const warn = levelWarnings(config, draft);
  if (warn.length) {
    const ok = await confirmDialog({
      title: 'Pegelsprung bestätigen',
      body: warn,
      confirmLabel: 'Trotzdem speichern',
      danger: true,
    });
    if (!ok) return false;
  }
  return putConfig(draft);
}

export async function putConfig(c: Config): Promise<boolean> {
  if (!sessionCanWrite(state.session)) return false;
  set({ saving: true, saveErrors: [] });
  try {
    await api.putConfig(c);
    set({ draft: null, saving: false });
    await loadConfig();
    notify('Konfiguration gespeichert');
    return true;
  } catch (e) {
    set({ saving: false, saveErrors: errorLines(e) });
    return false;
  }
}

function onConfigChanged() {
  if (isDirty(state)) set({ externalChange: true });
  else void loadConfig();
}

let started = false;
let socket: WebSocket | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | undefined;
/** Erhöht sich bei Abmeldung, damit alte Sockets nicht neu verbinden. */
let epoch = 0;

export const sessionState = (s: State) => sessionGate(s.session);
export const writable = (s: State) => sessionCanWrite(s.session);

/** Daten einer beendeten Sitzung verwerfen (nichts davon darf nach Abmeldung sichtbar bleiben). */
function clearData() {
  set({ snapshot: null, config: null, draft: null, configError: null, actions: [], logs: [], externalChange: false, saveErrors: [], ws: 'connecting', everConnected: false });
}

function toLogin() {
  epoch++;
  clearTimeout(reconnectTimer);
  const old = socket;
  socket = null;
  if (old) { old.onclose = null; old.close(); }
  setCsrf(null);
  clearData();
  set({ session: { authenticated: false, local: false } });
}

function adopt(session: Session) {
  setCsrf(session.csrf ?? null);
  set({ session, sessionError: null });
  epoch++;
  connect(0, epoch);
}

export async function loadSession(): Promise<void> {
  try {
    const session = await api.session();
    if (session.local || session.authenticated) adopt(session);
    else set({ session });
  } catch (e) {
    set({ sessionError: errorLines(e)[0] ?? 'Fehler' });
    reconnectTimer = setTimeout(() => void loadSession(), 3000);
  }
}

/** Anmeldung; wirft ApiError (401, 429 mit retryAfter). */
export async function login(password: string): Promise<void> {
  const r = await api.login(password);
  adopt({ authenticated: true, role: r.role, local: false, csrf: r.csrf });
}

export async function logout(): Promise<void> {
  try { await api.logout(); } catch (e) { if (!(e instanceof ApiError) || e.status !== 401) notify(errorLines(e)[0] ?? 'Fehler'); }
  toLogin();
}

export function start() {
  if (started) return;
  started = true;
  setUnauthorizedHandler(() => { if (state.session && !state.session.local && state.session.authenticated) toLogin(); });
  void loadSession();
}

function connect(attempt: number, ep: number) {
  if (ep !== epoch) return;
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  set({ ws: 'connecting' });
  let ws: WebSocket;
  try {
    ws = new WebSocket(`${proto}://${location.host}/api/ws`);
  } catch {
    scheduleReconnect(attempt, ep);
    return;
  }
  socket = ws;
  let opened = false;
  ws.onopen = () => {
    opened = true;
    set({ ws: 'open', everConnected: true });
    void loadStatic();
  };
  ws.onmessage = (ev) => {
    let msg: WsMessage;
    try {
      msg = JSON.parse(String(ev.data)) as WsMessage;
    } catch {
      return;
    }
    if (msg.type === 'state') set({ snapshot: msg.data });
    else if (msg.type === 'log') set({ logs: [...state.logs, msg.entry].slice(-500) });
    else if (msg.type === 'config_changed') onConfigChanged();
  };
  ws.onclose = () => {
    if (ep !== epoch) return;
    set({ ws: 'closed' });
    void recheckSession().then(() => scheduleReconnect(opened ? 0 : attempt + 1, ep));
  };
  ws.onerror = () => ws.close();
}

/** Im Netz: nach Verbindungsverlust prüfen, ob die Sitzung noch gilt (sonst Anmeldung zeigen). */
async function recheckSession() {
  if (!state.session || state.session.local) return;
  try {
    const s = await api.session();
    if (!s.authenticated) toLogin();
  } catch {
    /* Bridge nicht erreichbar: weiter versuchen */
  }
}

function scheduleReconnect(attempt: number, ep: number) {
  if (ep !== epoch) return;
  const delay = Math.min(10000, 500 * 2 ** attempt);
  clearTimeout(reconnectTimer);
  reconnectTimer = setTimeout(() => connect(attempt, ep), delay);
}