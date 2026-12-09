import type { Lighting } from './lighting';
// Alle Typen und Aufrufe der lokalen API (siehe API.md, api_version 1).
import { requestHeaders, type NetworkSession, type Session } from './access';

export type Color = string;
export type Conn = 'connected' | 'connecting' | 'disconnected';

export type Target =
  | { kind: 'cell'; channel: string; mix: string }
  | { kind: 'channel'; channel: string }
  | { kind: 'mix'; mix: string };

export type Curve =
  | { type: 'linear' }
  | { type: 'log'; k: number }
  | { type: 'points'; points: [number, number][] };

export type FaderStyle = 'two_colour' | 'gradient' | 'meter' | 'gradient_meter';
export type LedMode = 'static' | 'relative';
export type LedSource = 'position' | 'level';
export interface ColourStop {
  pos: number;
  color: Color;
}
/** Darstellung der LED-Leiste neben einem Fader (API.md, Fader-LEDs). */
export interface FaderLed {
  style: FaderStyle;
  mode: LedMode;
  source: LedSource;
  /** Leer = einfarbig in Slot-/Gruppenfarbe. */
  stops: ColourStop[];
  /** Ausschlag der Pegelanzeige (fehlt = Standard). */
  meter?: MeterTune;
}
/** Empfindlichkeit, Anzeigebereich und Ansprechverhalten der Pegelanzeige. */
export interface MeterTune {
  /** -20..+20 dB */
  gain_db: number;
  /** untere Grenze des Anzeigebereichs, -72..-12 dB */
  floor_db: number;
  /** Abfallzeit über die ganze Leiste in ms (0 = sofort) */
  release_ms: number;
  /** Spitzenhaltung in ms (0 = aus) */
  hold_ms: number;
}
export interface LedTemplate {
  id: string;
  name: string;
  led: FaderLed;
}

export interface Slot {
  name: string | null;
  channel: string | null;
  mix: string | null;
  color: Color | null;
  curve: Curve;
  min: number;
  max: number;
  /** null/fehlt = erben. */
  fader_led?: FaderLed | null;
}

export type GroupKind = 'mix' | 'channel' | 'free';

export interface Group {
  id: string;
  name: string;
  kind: GroupKind;
  channel: string | null;
  mix: string | null;
  alt: string | null;
  color: Color | null;
  fader_led?: FaderLed | null;
  slots: Slot[];
}

export interface Action {
  type: string;
  [param: string]: unknown;
}

export interface EncoderActions {
  cw: Action;
  ccw: Action;
}

export type MicType = 'dynamic' | 'condenser' | 'jack';
export type ScribbleMode = 'name' | 'group' | 'value';

export interface Config {
  schema_version: number;
  api: { port: number; token: string };
  wavelink: { port: number | null };
  timing: { touch_timeout_ms: number; send_interval_ms: number; motor_settle_ms: number };
  device: {
    mic: { type: MicType; gain: number };
    /** Wird aus `io` abgeleitet (feste Belegung); in der Datei leer. */
    routing?: Record<string, string[]>;
    volumes: Record<string, number>;
    /** Fest: game, chat, music, sample. */
    faders: string[];
    io: IoConfig;
    /** GoXLR-Effekte beim Start und nach Reset neutral/aus schreiben. */
    neutral_effects: boolean;
  };
  display: { brightness: number; scribble: ScribbleMode; fader_led: FaderLed; fader_led_swap: boolean; level_sim?: boolean; dark_on_sleep?: boolean; dark_on_lock?: boolean; dark_faders_down?: boolean };
  led_templates: LedTemplate[];
  lighting?: Lighting;
  monitoring: {
    /** Name des Mikrofon-Kanals in Wave Link (leer = nicht eingerichtet). */
    mic_channel: string;
    /** Name des Monitor-Mixes in Wave Link. */
    monitor_mix: string;
    mode: MonitorMode;
    trim_db: number;
    curve: Curve;
    saved_muted: boolean | null;
    user_mute: boolean;
    device_mute_on_all?: boolean;
  };
  groups: Group[];
  active_group: string;
  buttons: Record<string, Action>;
  encoders: Record<string, EncoderActions>;
}

export interface SlotState {
  index: number;
  name: string | null;
  color: Color | null;
  target: Target | null;
  level: number | null;
  fader: number;
  muted: boolean;
  touched: boolean;
  /** Was gerade an das Gerät geschrieben ist. */
  led?: LedState;
  /** Wave-Link-Pegel des Ziels (0..1 = -60..0 dBFS), solange die Bridge ihn abonniert. */
  meter?: number | null;
  /** Pegelanzeige: Füllung (0..1) nach Empfindlichkeit, Bereich und Ansprechverhalten; null = kein Ton. */
  sim_fill?: number | null;
}

/** Line In, Console, Line Out (feste Belegung). */
export interface InputIo { enabled: boolean; volume: number; monitor: boolean }
export type LineOutMode = 'off' | 'headphones';
export interface IoConfig {
  line_in: InputIo;
  console: InputIo;
  line_out: { mode: LineOutMode; volume: number; mic_monitor: boolean };
}

/** Zeile der Tabelle "Belegung" (`GET /api/belegung`). */
export interface BelegungRow { device: string; channel: string; direction: string; usage: string; active: boolean }
export interface Belegung { rows: BelegungRow[]; routing: Record<string, string[]> }

/** Pegelanzeige über Ersatzsignal (Snapshot-Feld `levelsim`). */
export interface LevelSimLive {
  enabled: boolean;
  playing: boolean;
  problems: string[];
}

export interface LedState {
  style: FaderStyle;
  colour_one: Color;
  colour_two: Color;
}

export interface MatrixChannel {
  id: string;
  name: string;
  type: string;
  level: number;
  muted: boolean;
  mixes: { id: string; level: number; muted: boolean }[];
}
export interface MatrixMix {
  id: string;
  name: string;
  level: number;
  muted: boolean;
}
export interface Matrix {
  channels: MatrixChannel[];
  mixes: MatrixMix[];
}

export type MonitorMode = 'direct' | 'wavelink';

export interface MonitoringState {
  mode: MonitorMode;
  /** Kanal- und Mixname wurden in Wave Link gefunden. */
  resolved: boolean;
  /** Das Mikrofon hat eine Zelle im Monitor-Mix. */
  cell_present: boolean;
  user_mute: boolean;
  device_muted?: boolean;
  /** Wave-Link-Pegel des Mikrofons im Monitor-Mix (0..1). */
  level: number | null;
  /** Mic-Monitor-Pegel am GoXLR (0..255). */
  volume: number;
  trim_db: number;
  mic_channel: string;
  monitor_mix: string;
}

export interface Snapshot {
  monitoring: MonitoringState;
  connections: { goxlr: Conn; wavelink: Conn; streamdeck_clients: number };
  goxlr: { firmware: string; serial: string; mic_level: number } | null;
  active_group: string;
  slots: SlotState[];
  buttons_pressed: string[];
  matrix: Matrix;
  levelsim?: LevelSimLive;
}

export interface LogEntry {
  time: string;
  level: 'info' | 'warn' | 'error';
  msg: string;
}

export interface ActionParam {
  name: string;
  kind: 'slot' | 'group' | 'bool' | 'number' | 'choice';
  min?: number;
  max?: number;
  /** Nur bei `choice`: erlaubte Werte. */
  options?: string[];
}
export interface ActionInfo {
  type: string;
  label: string;
  params: ActionParam[];
}

export interface BackupInfo {
  name: string;
  time: string;
  size: number;
}
export interface VersionInfo {
  name: string;
  version: string;
  api_version: number;
  schema_version: number;
}
export interface StreamDeckInfo {
  token: string;
  clients: number;
  plugin_available: boolean;
  plugin_url: string;
}
export interface SystemInfo {
  version: string;
  config_path: string;
  autostart: { enabled: boolean };
}
/** GET/POST /api/update (nur lokal): Prüfung auf neue Versionen bei GitHub. */
export interface UpdateInfo {
  check: boolean;
  current: string;
  repo: string | null;
  latest: string | null;
  url: string | null;
  available: boolean;
  /** Unix-Sekunden der letzten Prüfung. */
  checked_at: number | null;
  error: string | null;
}

export type WsMessage =
  | { type: 'state'; data: Snapshot }
  | { type: 'log'; entry: LogEntry }
  | { type: 'config_changed' }
  | { type: 'action_result'; id: string; ok: boolean; error: string | null };

export const BUTTON_NAMES = [
  'Fader1Mute', 'Fader2Mute', 'Fader3Mute', 'Fader4Mute', 'MicrophoneMute', 'Bleep',
  'EffectSelect1', 'EffectSelect2', 'EffectSelect3', 'EffectSelect4', 'EffectSelect5', 'EffectSelect6',
  'EffectFx', 'EffectMegaphone', 'EffectRobot', 'EffectHardTune',
  'SamplerSelectA', 'SamplerSelectB', 'SamplerSelectC',
  'SamplerTopLeft', 'SamplerTopRight', 'SamplerBottomLeft', 'SamplerBottomRight', 'SamplerClear',
] as const;
export const ENCODER_NAMES = ['Pitch', 'Gender', 'Reverb', 'Echo'] as const;
export const ROUTING_INPUTS = ['mic', 'line_in', 'console', 'system', 'game', 'chat', 'music', 'sample'] as const;
export const ROUTING_OUTPUTS = ['headphones', 'broadcast', 'chat_mic', 'sampler', 'line_out'] as const;
export const VOLUME_KEYS = ['headphones'] as const;

/** Fehler mit lesbarer Nachricht; bei 422 stehen die Einzelfehler in `errors`. */
export class ApiError extends Error {
  status: number;
  errors: string[];
  retryAfter: number | null;
  constructor(status: number, message: string, errors: string[] = [], retryAfter: number | null = null) {
    super(message);
    this.status = status;
    this.errors = errors;
    this.retryAfter = retryAfter;
  }
}

/** CSRF-Token der Netz-Sitzung (leer lokal); wird bei schreibenden Anfragen mitgesendet. */
let csrfToken: string | null = null;
export const setCsrf = (t: string | null) => { csrfToken = t || null; };
/** Wird bei 401 einer API-Antwort aufgerufen (Sitzung abgelaufen), außer beim Login selbst. */
let onUnauthorized: (() => void) | null = null;
export const setUnauthorizedHandler = (f: (() => void) | null) => { onUnauthorized = f; };

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  let res: Response;
  try {
    res = await fetch(path, {
      method,
      headers: requestHeaders(method, body !== undefined, csrfToken),
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
  } catch {
    throw new ApiError(0, 'Bridge nicht erreichbar');
  }
  const text = await res.text();
  let json: unknown = null;
  if (text) {
    try {
      json = JSON.parse(text);
    } catch {
      json = null;
    }
  }
  if (!res.ok) {
    const j = (json ?? {}) as { error?: string; errors?: string[]; retry_after_seconds?: number };
    const errors = Array.isArray(j.errors) ? j.errors : [];
    const header = Number(res.headers.get('Retry-After'));
    const retry = typeof j.retry_after_seconds === 'number' ? j.retry_after_seconds : header > 0 ? header : null;
    if (res.status === 401 && path !== '/api/login' && path !== '/api/session') onUnauthorized?.();
    throw new ApiError(res.status, j.error ?? errors[0] ?? `Fehler ${res.status}`, errors, retry);
  }
  return json as T;
}

export interface LatencyStage { n: number; mean?: number; p50?: number; p95?: number; max?: number }
export interface LatencyReport {
  running: boolean;
  seconds: number | null;
  samples: number;
  stages: Record<'detect' | 'read' | 'core' | 'hold' | 'wl_queue' | 'wl_reply' | 'to_wire' | 'to_reply', LatencyStage>;
  all_reads: LatencyStage;
}

export const api = {
  version: () => request<VersionInfo>('GET', '/api/version'),
  state: () => request<Snapshot>('GET', '/api/state'),
  config: () => request<Config>('GET', '/api/config'),
  putConfig: (c: Config) => request<unknown>('PUT', '/api/config', c),
  actions: () => request<ActionInfo[]>('GET', '/api/actions'),
  postAction: (a: Action) => request<{ ok: boolean }>('POST', '/api/actions', { ...a, source: 'web' }),
  backups: () => request<BackupInfo[]>('GET', '/api/backups'),
  restoreBackup: (name: string) =>
    request<unknown>('POST', `/api/backups/${encodeURIComponent(name)}/restore`),
  deviceApply: () => request<unknown>('POST', '/api/device/apply'),
  logs: (limit = 200) => request<LogEntry[]>('GET', `/api/logs?limit=${limit}`),
  streamdeck: () => request<StreamDeckInfo>('GET', '/api/streamdeck'),
  system: () => request<SystemInfo>('GET', '/api/system'),
  belegung: () => request<Belegung>('GET', '/api/belegung'),
  powerSimulate: (event: string) => request<{ ok: boolean; dark: boolean }>('POST', '/api/power/simulate', { event }),
  ledTest: (slot: number, led: FaderLed, sweep: boolean) => request<{ ok: boolean }>('POST', '/api/led/test', { slot, led, sweep }),
  ledTestStop: () => request<{ ok: boolean }>('DELETE', '/api/led/test'),
  lightingTest: (lighting: Lighting, state: string) => request<{ ok: boolean; seconds: number }>('POST', '/api/lighting/test', { lighting, state, seconds: 10 }),
  lightingTestStop: () => request<{ ok: boolean }>('DELETE', '/api/lighting/test'),
  latencyGet: () => request<LatencyReport>('GET', '/api/latency'),
  latencyAction: (action: 'start' | 'stop') => request<LatencyReport>('POST', '/api/latency', { action }),
  setAutostart: (enabled: boolean) => request<unknown>('POST', '/api/system/autostart', { enabled }),
  update: () => request<UpdateInfo>('GET', '/api/update'),
  setUpdate: (body: { check?: boolean; now?: boolean }) => request<UpdateInfo>('POST', '/api/update', body),
  session: () => request<Session>('GET', '/api/session'),
  login: (password: string) => request<{ ok: boolean; role: Role; csrf: string }>('POST', '/api/login', { password }),
  logout: () => request<unknown>('POST', '/api/logout'),
  network: () => request<NetworkStatus>('GET', '/api/network'),
  putNetwork: (p: Partial<NetworkSettings>) => request<unknown>('PUT', '/api/network', p),
  setPassword: (role: Role, password: string) => request<unknown>('POST', '/api/network/password', { role, password }),
  removeViewerPassword: () => request<unknown>('DELETE', '/api/network/password/viewer'),
  revokeSessions: () => request<unknown>('DELETE', '/api/network/sessions'),
  revokeSession: (short: string) => request<unknown>('DELETE', `/api/network/sessions/${encodeURIComponent(short)}`),
};

export type Role = 'admin' | 'viewer';
export interface NetworkSettings {
  enabled: boolean;
  port: number;
  hosts: string[];
  mdns: boolean;
  mdns_name: string;
  session_hours: number;
}
export interface NetworkStatus extends NetworkSettings {
  password_set: boolean;
  viewer_password_set: boolean;
  addresses: { ip: string; adapter: string; url: string }[];
  listening: string[];
  errors: string[];
  mdns_active: boolean;
  urls: string[];
  sessions: NetworkSession[];
  firewall: { enable: string[]; disable: string[] };
  exe: string;
}

export const EXPORT_URL = '/api/config/export';
export const PLUGIN_URL = '/api/streamdeck/plugin';

/** Fehlertext für die Anzeige (mehrere 422-Fehler als Liste). */
export function errorLines(e: unknown): string[] {
  if (e instanceof ApiError) return e.errors.length ? e.errors : [e.message];
  return [e instanceof Error ? e.message : String(e)];
}
