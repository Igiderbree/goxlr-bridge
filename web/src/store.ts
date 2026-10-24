// Zentraler Zustand: Snapshot (WebSocket), gespeicherte Konfiguration, Entwurf, Logs.
import { useEffect, useState } from 'preact/hooks';
import { api, errorLines, type ActionInfo, type Config, type LogEntry, type Snapshot, type WsMessage } from './api';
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
}

let state: State = {
  snapshot: null, ws: 'connecting', everConnected: false, config: null, draft: null, configError: null,
  actions: [], logs: [], externalChange: false, saving: false, saveErrors: [], notice: null,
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
  if (!draft || !config) return false;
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
export function start() {
  if (started) return;
  started = true;
  connect();
}

function connect(attempt = 0) {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  set({ ws: 'connecting' });
  let ws: WebSocket;
  try {
    ws = new WebSocket(`${proto}://${location.host}/api/ws`);
  } catch {
    scheduleReconnect(attempt);
    return;
  }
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
    set({ ws: 'closed' });
    scheduleReconnect(opened ? 0 : attempt + 1);
  };
  ws.onerror = () => ws.close();
}

function scheduleReconnect(attempt: number) {
  const delay = Math.min(10000, 500 * 2 ** attempt);
  setTimeout(() => connect(attempt), delay);
}
