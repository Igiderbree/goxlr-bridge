// Mock der goxlr-bridge-API (API.md, api_version 1) fuer die Entwicklung der Weboberflaeche.
// Start: node mock/server.mjs   (Port 47800, nur Loopback)
// Zugriffsmodus: MOCK_MODE=local|lan-admin|lan-viewer oder im Browser /?mode=lan-viewer (setzt ein Cookie).
//   lan-*: Anmeldung noetig. Passwort Administrator: geheim12345, Nur Ansicht: ansehen12345,
//   Passwort "sperre" liefert 429 (Sperrzeit), alles andere 401. Nur-lokal-Pfade liefern 403, Viewer-Schreibzugriffe 403.
import http from 'node:http';
import { WebSocketServer } from 'ws';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const PORT = Number(process.env.MOCK_PORT || 47800);

const ch = (id, name, type) => ({ id, name, type });
const CHANNELS = [
  ch('PCM_IN_01_V_00_SD1', 'Chat', 'Software'),
  ch('PCM_OUT_00_V_12_SD7', 'Musik', 'Software'),
  ch('PCM_IN_02_V_00_SD2', 'Spiel', 'Software'),
  ch('PCM_IN_03_V_00_SD3', 'System', 'Software'),
  ch('PCM_IN_04_V_00_SD4', 'Browser', 'Software'),
  ch('HW_IN_00_MIC', 'Mikrofon', 'Hardware'),
];
const MIXES = [
  { id: 'MIX_PERSONAL', name: 'Personal Mix' },
  { id: 'MIX_STREAM', name: 'Stream Mix' },
];
const matrix = {
  channels: CHANNELS.map((c, i) => ({
    ...c,
    level: 1.0,
    muted: false,
    mixes: MIXES.map((m, j) => ({ id: m.id, level: 0.5 + ((i + j) % 4) * 0.12, muted: false })),
  })),
  mixes: MIXES.map((m) => ({ ...m, level: 1.0, muted: false })),
};

const slot = (channel, mix, color, extra = {}) => ({
  name: null, channel, mix, color, curve: { type: 'linear' }, min: 0, max: 1, fader_led: null, ...extra,
});

let config = {
  schema_version: 1,
  api: { port: PORT, token: '***' },
  wavelink: { port: null },
  timing: { touch_timeout_ms: 1500, send_interval_ms: 40, motor_settle_ms: 700 },
  device: {
    mic: { type: 'dynamic', gain: 50 },
    io: { line_in: { enabled: true, volume: 180, monitor: false }, console: { enabled: false, volume: 192, monitor: false }, line_out: { mode: 'off', volume: 0, mic_monitor: false } },
    volumes: { system: 255, mic: 255, headphones: 100 },
    faders: ['game', 'chat', 'music', 'sample'],
    neutral_effects: true,
  },
  display: {
    brightness: 80, scribble: 'name', fader_led_swap: false, level_sim: false,
    fader_led: { style: 'gradient', mode: 'static', source: 'position', stops: [{ pos: 0, color: '#00FF00' }, { pos: 1, color: '#FF0000' }] },
  },
  led_templates: [
    { id: 't1', name: 'Mein Ampel-Verlauf', led: { style: 'two_colour', mode: 'relative', source: 'level', stops: [{ pos: 0, color: '#00C853' }, { pos: 0.7, color: '#FFD600' }, { pos: 1, color: '#FF1744' }] } },
  ],
  monitoring: { mic_channel: 'Mikrofon', monitor_mix: 'Personal Mix', mode: 'wavelink', trim_db: 0, curve: { type: 'linear' }, saved_muted: null, user_mute: false },
  groups: [
    {
      id: 'g1', name: 'Personal Mix', kind: 'mix', channel: null, mix: 'MIX_PERSONAL', alt: 'g3', color: '#3B82F6', fader_led: null,
      slots: [
        slot('PCM_IN_01_V_00_SD1', null, '#3B82F6'),
        slot('PCM_OUT_00_V_12_SD7', null, '#22C55E', { curve: { type: 'log', k: 2 }, fader_led: { style: 'two_colour', mode: 'relative', source: 'position', stops: [{ pos: 0, color: '#00FF00' }, { pos: 0.5, color: '#FFFF00' }, { pos: 1, color: '#FF0000' }] } }),
        slot('PCM_IN_02_V_00_SD2', null, '#F59E0B', { name: 'Game' }),
        slot('PCM_IN_03_V_00_SD3', null, null),
      ],
    },
    {
      id: 'g2', name: 'Stream Mix', kind: 'mix', channel: null, mix: 'MIX_STREAM', alt: null, color: '#A855F7', fader_led: { style: 'gradient_meter', mode: 'static', source: 'position', stops: [{ pos: 0, color: '#A855F7' }, { pos: 1, color: '#FFFFFF' }] },
      slots: [
        slot('PCM_IN_01_V_00_SD1', null, null),
        slot('PCM_OUT_00_V_12_SD7', null, null, { curve: { type: 'points', points: [[0, 0], [0.5, 0.2], [1, 1]] } }),
        slot('PCM_IN_02_V_00_SD2', null, null, { min: 0.1, max: 0.9 }),
        slot(null, null, null),
      ],
    },
    {
      id: 'g3', name: 'Musik-Zeile', kind: 'channel', channel: 'PCM_OUT_00_V_12_SD7', mix: null, alt: 'g1', color: '#22C55E', fader_led: null,
      slots: [slot(null, 'MIX_PERSONAL', null), slot(null, 'MIX_STREAM', null), slot(null, null, null), slot(null, null, null)],
    },
  ],
  active_group: 'g1',
  buttons: {
    Fader1Mute: { type: 'slot.mute.toggle', slot: 0 },
    Fader2Mute: { type: 'slot.mute.toggle', slot: 1 },
    Fader3Mute: { type: 'slot.mute.toggle', slot: 2 },
    Fader4Mute: { type: 'slot.mute.toggle', slot: 3 },
    EffectSelect1: { type: 'group.select', id: 'g1' },
    EffectSelect2: { type: 'group.select', id: 'g2' },
    EffectSelect3: { type: 'group.select', id: 'g3' },
    EffectFx: { type: 'view.toggle' },
  },
  encoders: { Pitch: { cw: { type: 'group.next' }, ccw: { type: 'group.prev' } } },
};

const ACTIONS = [
  { type: 'noop', label: 'Keine Aktion', params: [] },
  { type: 'group.select', label: 'Gruppe aktivieren', params: [{ name: 'id', kind: 'group' }] },
  { type: 'group.next', label: 'Nächste Gruppe', params: [] },
  { type: 'group.prev', label: 'Vorherige Gruppe', params: [] },
  { type: 'view.toggle', label: 'Ansicht wechseln (alt)', params: [] },
  { type: 'monitoring.mode', label: 'Monitoring-Modus', params: [{ name: 'mode', kind: 'choice', options: ['direct', 'wavelink', 'toggle'] }] },
  { type: 'slot.mute.toggle', label: 'Mute umschalten', params: [{ name: 'slot', kind: 'slot', min: 0, max: 3 }] },
  { type: 'slot.mute.set', label: 'Mute setzen', params: [{ name: 'slot', kind: 'slot', min: 0, max: 3 }, { name: 'muted', kind: 'bool' }] },
  { type: 'slot.level.set', label: 'Fader setzen', params: [{ name: 'slot', kind: 'slot', min: 0, max: 3 }, { name: 'value', kind: 'number', min: 0, max: 1 }] },
  { type: 'slot.level.step', label: 'Fader verschieben', params: [{ name: 'slot', kind: 'slot', min: 0, max: 3 }, { name: 'delta', kind: 'number', min: -1, max: 1 }] },
  { type: 'device.reapply', label: 'GoXLR neu schreiben', params: [] },
  { type: 'config.reload', label: 'Konfiguration neu laden', params: [] },
  { type: 'target', label: 'Ziel steuern (Zelle, Zeile, Spalte)', params: [{ name: 'target', kind: 'target' }, { name: 'op', kind: 'target_op' }, { name: 'long_press_all', kind: 'bool' }, { name: 'direct_monitor', kind: 'bool_opt' }] },
];

const TOKEN = 'mock-token-0123456789abcdef';
let autostart = false;
let backups = [
  { name: 'config-20261023-210500.json', time: '2026-10-23T21:05:00Z', size: 2411 },
  { name: 'config-20261024-031500.json', time: '2026-10-24T03:15:00Z', size: 2433 },
];
const logs = [];
function log(level, msg) {
  const entry = { time: new Date().toISOString(), level, msg };
  logs.push(entry);
  if (logs.length > 500) logs.shift();
  broadcast({ type: 'log', entry });
}

const faders = [210, 140, 90, 255];
const touched = [false, false, false, false];
let micLevel = 12;
let pressed = [];
const muted = {}; // slot index -> bool

function evalCurve(c, x) {
  if (c.type === 'log') return Math.log1p(c.k * x) / Math.log1p(c.k);
  if (c.type === 'points') {
    const p = c.points;
    for (let i = 1; i < p.length; i++) {
      if (x <= p[i][0]) {
        const [x0, y0] = p[i - 1], [x1, y1] = p[i];
        return x1 === x0 ? y1 : y0 + ((x - x0) / (x1 - x0)) * (y1 - y0);
      }
    }
    return p[p.length - 1][1];
  }
  return x;
}

// --- Fader-LEDs (Rechnung wie API.md) ---
const HEXRE = /^#[0-9a-fA-F]{6}$/;
function mockLatency() {
  const stage = (p50) => ({ n: 40, mean: p50, p50, p95: p50 * 2, max: p50 * 3 });
  return { running: false, seconds: 5, samples: 40, stages: { detect: stage(6), read: stage(4), core: stage(0.1), hold: stage(0), wl_queue: stage(0.2), wl_reply: stage(3), to_wire: stage(7), to_reply: stage(10) }, all_reads: stage(4) };
}

function validateLed(l) {
  const e = [];
  if (!l || typeof l !== 'object') return ['led: Objekt erwartet'];
  if (!['two_colour', 'gradient', 'meter', 'gradient_meter'].includes(l.style)) e.push('led.style: two_colour, gradient, meter oder gradient_meter erwartet');
  if (!['static', 'relative'].includes(l.mode)) e.push('led.mode: static oder relative erwartet');
  if (!['position', 'level'].includes(l.source)) e.push('led.source: position oder level erwartet');
  const st = l.stops;
  if (!Array.isArray(st)) e.push('led.stops: Liste erwartet');
  else if (st.length) {
    if (st.length < 2 || st.length > 8) e.push('led.stops: leer oder 2 bis 8 Stützpunkte');
    st.forEach((s, i) => {
      if (!(s.pos >= 0 && s.pos <= 1)) e.push(`led.stops[${i}].pos: 0..1 erwartet`);
      if (typeof s.color !== 'string' || !HEXRE.test(s.color)) e.push(`led.stops[${i}].color: #RRGGBB erwartet`);
      if (i > 0 && !(s.pos > st[i - 1].pos)) e.push(`led.stops[${i}].pos: muss streng aufsteigend sein`);
    });
  }
  return e;
}
const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const hex = (a) => '#' + a.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('').toUpperCase();
function colourAt(stops, v) {
  const q = Math.round(Math.min(1, Math.max(0, v)) * 16) / 16;
  if (q <= stops[0].pos) return hex(rgb(stops[0].color));
  for (let i = 1; i < stops.length; i++) {
    if (q <= stops[i].pos) {
      const a = stops[i - 1], b = stops[i], t = (q - a.pos) / (b.pos - a.pos), x = rgb(a.color), y = rgb(b.color);
      return hex(x.map((c, k) => c + (y[k] - c) * t));
    }
  }
  return hex(rgb(stops[stops.length - 1].color));
}
function ledFor(g, s, i, level) {
  const led = (ledTest && ledTest.slot === i ? ledTest.led : null) ?? s?.fader_led ?? g?.fader_led ?? config.display.fader_led;
  const base = (s?.color ?? g?.color ?? '#00FF00').toUpperCase();
  let one = base, two = base;
  if (led.stops.length) {
    if (led.mode === 'relative') one = two = colourAt(led.stops, led.source === 'level' ? (level ?? 0) : faders[i] / 255);
    else { one = led.stops[0].color.toUpperCase(); two = led.stops[led.stops.length - 1].color.toUpperCase(); }
  }
  return { style: led.style, colour_one: one, colour_two: two };
}
let ledTest = null;
let ledTestTimer = null;

function monitoringState() {
  const m = config.monitoring;
  return {
    mode: m.mode, resolved: !!m.mic_channel && !!m.monitor_mix, cell_present: true, user_mute: !!m.user_mute,
    level: 0.5, volume: m.mode === 'direct' ? 128 : 0, trim_db: m.trim_db, mic_channel: m.mic_channel, monitor_mix: m.monitor_mix,
  };
}

function snapshot() {
  const g = config.groups.find((x) => x.id === config.active_group) ?? config.groups[0];
  const slots = [0, 1, 2, 3].map((i) => {
    const s = g?.slots[i];
    const channel = g?.kind === 'channel' ? g.channel : s?.channel;
    const mix = g?.kind === 'mix' ? g.mix : s?.mix;
    let target = null;
    if (channel && mix) target = { kind: 'cell', channel, mix };
    else if (channel) target = { kind: 'channel', channel };
    else if (mix) target = { kind: 'mix', mix };
    if (!target || !s) return { index: i, name: null, color: null, target: null, level: null, fader: faders[i], muted: false, touched: touched[i], led: ledFor(g, s, i, null) };
    const name = s.name || matrix.channels.find((c) => c.id === channel)?.name || matrix.mixes.find((m) => m.id === mix)?.name || null;
    const y = evalCurve(s.curve, faders[i] / 255);
    return { index: i, name, color: s.color ?? g.color, target, level: s.min + y * (s.max - s.min), fader: faders[i], muted: !!muted[i], touched: touched[i], led: ledFor(g, s, i, s.min + y * (s.max - s.min)), meter: 0.55 + 0.35 * Math.abs(Math.sin(Date.now() / 700 + i)) };
  });
  return {
    connections: { goxlr: 'connected', wavelink: 'connected', streamdeck_clients: [...clients].filter((c) => c.sd).length },
    goxlr: { firmware: '1.4.3 (build 110)', serial: 'S210806377CQK', mic_level: Math.round(micLevel) },
    monitoring: monitoringState(),
    active_group: config.active_group,
    slots,
    buttons_pressed: pressed,
    matrix,
    levelsim: config.display.level_sim
      ? (process.env.MOCK_LEVELSIM === 'problem'
        ? { enabled: true, playing: false, problems: ['Chat (2- TC-HELICON GoXLR) ist das Windows-Standardgerät (Standard); es darf nicht verwendet werden'] }
        : { enabled: true, playing: true, problems: [] })
      : { enabled: false, playing: false, problems: [] },
  };
}

function validate(c) {
  const e = [];
  if (!['dynamic', 'condenser', 'jack'].includes(c?.device?.mic?.type)) e.push('device.mic.type: dynamic, condenser oder jack erwartet');
  const gain = c?.device?.mic?.gain;
  if (!(gain >= 0 && gain <= 72)) e.push('device.mic.gain: 0..72 erwartet');
  if (!(c?.display?.brightness >= 0 && c.display.brightness <= 100)) e.push('display.brightness: 0..100 erwartet');
  if (!Array.isArray(c.groups) || !c.groups.length) e.push('groups: mindestens eine Gruppe erforderlich');
  const ids = new Set();
  for (const g of c.groups ?? []) {
    if (ids.has(g.id)) e.push(`groups: doppelte ID ${g.id}`);
    ids.add(g.id);
    if (!g.name?.trim()) e.push(`groups[${g.id}].name: darf nicht leer sein`);
    if (g.slots?.length !== 4) e.push(`groups[${g.id}].slots: genau 4 Slots erforderlich`);
    if (g.kind === 'mix' && !g.mix) e.push(`groups[${g.id}].mix: bei Typ mix erforderlich`);
    if (g.kind === 'channel' && !g.channel) e.push(`groups[${g.id}].channel: bei Typ channel erforderlich`);
  }
  if (!ids.has(c.active_group)) e.push('active_group: unbekannte Gruppe');
  if (c.display?.fader_led) validateLed(c.display.fader_led).forEach((m) => e.push('display.fader_led: ' + m));
  for (const g of c.groups ?? []) {
    if (g.fader_led) validateLed(g.fader_led).forEach((m) => e.push('groups[' + g.id + '].fader_led: ' + m));
    (g.slots ?? []).forEach((s, i) => { if (s.fader_led) validateLed(s.fader_led).forEach((m) => e.push('groups[' + g.id + '].slots[' + i + '].fader_led: ' + m)); });
  }
  for (const t of c.led_templates ?? []) validateLed(t.led).forEach((m) => e.push('led_templates[' + t.id + ']: ' + m));
  return e;
}

function broadcast(msg) {
  const text = JSON.stringify(msg);
  for (const c of clients) if (c.ws.readyState === 1) c.ws.send(text);
}

function runAction(a) {
  const gi = config.groups.findIndex((g) => g.id === config.active_group);
  switch (a.type) {
    case 'noop': break;
    case 'group.select':
      if (!config.groups.some((g) => g.id === a.id)) throw new Error('Unbekannte Gruppe');
      config.active_group = a.id; break;
    case 'group.next': config.active_group = config.groups[(gi + 1) % config.groups.length].id; break;
    case 'group.prev': config.active_group = config.groups[(gi + config.groups.length - 1) % config.groups.length].id; break;
    case 'monitoring.mode': {
      if (!['direct', 'wavelink', 'toggle'].includes(a.mode)) throw new Error('mode: direct, wavelink oder toggle erwartet');
      config.monitoring.mode = a.mode === 'toggle' ? (config.monitoring.mode === 'direct' ? 'wavelink' : 'direct') : a.mode;
      log('info', 'Monitoring-Modus: ' + config.monitoring.mode);
      break;
    }
    case 'view.toggle': { const alt = config.groups[gi]?.alt; if (alt) config.active_group = alt; break; }
    case 'slot.mute.toggle': muted[a.slot] = !muted[a.slot]; break;
    case 'slot.mute.set': muted[a.slot] = !!a.muted; break;
    case 'slot.level.set': faders[a.slot] = Math.round(Math.max(0, Math.min(1, a.value)) * 255); break;
    case 'slot.level.step': faders[a.slot] = Math.max(0, Math.min(255, Math.round(faders[a.slot] + a.delta * 255))); break;
    case 'device.reapply': log('info', 'GoXLR-Konfiguration neu geschrieben'); break;
    case 'config.reload': broadcast({ type: 'config_changed' }); break;
    default: throw new Error(`Unbekannte Aktion ${a.type}`);
  }
  log('info', `Aktion ${a.type}`);
}

const clients = new Set();

function readBody(req) {
  return new Promise((resolve) => {
    let d = '';
    req.on('data', (c) => (d += c));
    req.on('end', () => { try { resolve(d ? JSON.parse(d) : {}); } catch { resolve(null); } });
  });
}
function send(res, status, body, headers = {}) {
  const isBuf = Buffer.isBuffer(body);
  res.writeHead(status, { 'Content-Type': isBuf ? 'application/octet-stream' : 'application/json', ...headers });
  res.end(isBuf ? body : JSON.stringify(body));
}
function masked() {
  return { ...config, api: { ...config.api, token: '***' } };
}


// --- Netzwerkzugriff / Sitzung (Simulation von API.md "Netzwerkzugriff") ---
const DEFAULT_MODE = process.env.MOCK_MODE || 'local';
const MODES = ['local', 'lan-admin', 'lan-viewer'];
const sessions = new Map(); // id -> { role, csrf, ip, created, last }
const PASSWORDS = { admin: 'geheim12345', viewer: 'ansehen12345' };
let netCfg = {
  enabled: false, port: 47801, hosts: [], mdns: true, mdns_name: 'goxlr-bridge', session_hours: 12,
  password_set: false, viewer_password_set: false,
};
const FAKE_ADDRS = [{ ip: '192.168.178.23', adapter: 'Ethernet' }, { ip: '10.0.0.5', adapter: 'WLAN' }];
const cookies = (req) => Object.fromEntries((req.headers.cookie || '').split(';').map((c) => c.trim().split('=')).filter((a) => a[0]).map(([k, ...v]) => [k, v.join('=')]));
function modeOf(req) {
  const m = cookies(req).mockmode;
  return MODES.includes(m) ? m : DEFAULT_MODE;
}
function sessionOf(req) {
  const id = cookies(req).gxb_session;
  return id && sessions.get(id) ? { id, ...sessions.get(id) } : null;
}
function networkStatus() {
  const exe = 'C:\\Users\\mock\\goxlr-bridge\\goxlr-bridge.exe';
  const urls = FAKE_ADDRS.map((a) => `http://${a.ip}:${netCfg.port}/`);
  if (netCfg.mdns) urls.push(`http://${netCfg.mdns_name}.local:${netCfg.port}/`);
  netCfg.hosts.forEach((h) => urls.push(`http://${h}:${netCfg.port}/`));
  const tcp = 'goxlr-bridge Weboberfläche (Privat)', udp = 'goxlr-bridge mDNS (Privat)';
  const enable = [`New-NetFirewallRule -DisplayName "${tcp}" -Direction Inbound -Action Allow -Protocol TCP -LocalPort ${netCfg.port} -Program "${exe}" -Profile Private`];
  const disable = [`Remove-NetFirewallRule -DisplayName "${tcp}"`];
  if (netCfg.mdns) {
    enable.push(`New-NetFirewallRule -DisplayName "${udp}" -Direction Inbound -Action Allow -Protocol UDP -LocalPort 5353 -Program "${exe}" -Profile Private`);
    disable.push(`Remove-NetFirewallRule -DisplayName "${udp}"`);
  }
  return {
    ...netCfg,
    addresses: FAKE_ADDRS.map((a) => ({ ...a, url: `http://${a.ip}:${netCfg.port}/` })),
    listening: netCfg.enabled ? FAKE_ADDRS.map((a) => `${a.ip}:${netCfg.port}`) : [],
    errors: netCfg.enabled && process.env.MOCK_NET_ERROR ? ['10.0.0.5:47801: Adresse wird bereits verwendet'] : [],
    mdns_active: netCfg.enabled && netCfg.mdns,
    urls,
    sessions: [...sessions.entries()].map(([id, s]) => ({ short: id.slice(0, 8), role: s.role, created: new Date(s.created).toISOString(), idle_seconds: Math.round((Date.now() - s.last) / 1000), ip: s.ip, agent: 'Mozilla/5.0 (Mock)' })),
    firewall: { enable, disable },
    exe,
  };
}
const LOCAL_ONLY = [/^\/api\/network/, /^\/api\/system/, /^\/api\/streamdeck/, /^\/api\/backups/, /^\/api\/led\/probe/, /^\/api\/levelsim/];
let failCount = 0;

/** Gibt true zurueck, wenn die Anfrage hier beantwortet wurde. */
async function netGate(req, res, p, m) {
  const mode = modeOf(req);
  const local = mode === 'local';
  const sess = sessionOf(req);
  if (m === 'GET' && p === '/api/session') {
    if (local) return send(res, 200, { authenticated: true, role: 'admin', local: true, csrf: '' }), true;
    if (!sess) return send(res, 200, { authenticated: false, local: false }), true;
    return send(res, 200, { authenticated: true, role: sess.role, local: false, csrf: sess.csrf }), true;
  }
  if (m === 'POST' && p === '/api/login') {
    if (local) return send(res, 200, { ok: true, local: true, role: 'admin' }), true;
    const body = (await readBody(req)) || {};
    if (body.password === 'sperre') return send(res, 429, { error: 'Zu viele Fehlversuche', retry_after_seconds: 754 }, { 'Retry-After': '754' }), true;
    await new Promise((r) => setTimeout(r, 400));
    const want = mode === 'lan-viewer' ? PASSWORDS.viewer : PASSWORDS.admin;
    if (body.password !== want) { failCount++; return send(res, 401, { error: 'Passwort falsch' }), true; }
    const id = Math.random().toString(16).slice(2).padEnd(16, '0') + Date.now().toString(16);
    const role = mode === 'lan-viewer' ? 'viewer' : 'admin';
    const csrf = Math.random().toString(36).slice(2);
    sessions.set(id, { role, csrf, ip: req.socket.remoteAddress || '127.0.0.1', created: Date.now(), last: Date.now() });
    return send(res, 200, { ok: true, role, csrf }, { 'Set-Cookie': `gxb_session=${id}; HttpOnly; SameSite=Strict; Path=/` }), true;
  }
  if (local) return false;
  // Netz-Modus: UI-Dateien frei, alles andere nur mit Sitzung
  if (!p.startsWith('/api/')) return false;
  if (!sess) return send(res, 401, { error: 'Anmeldung erforderlich' }), true;
  sess.last = Date.now(); sessions.get(sess.id).last = Date.now();
  if (m === 'POST' && p === '/api/logout') { sessions.delete(sess.id); return send(res, 200, { ok: true }, { 'Set-Cookie': 'gxb_session=; Max-Age=0; Path=/' }), true; }
  if (LOCAL_ONLY.some((r) => r.test(p))) return send(res, 403, { error: 'nur lokal' }), true;
  if (m !== 'GET') {
    if (req.headers['x-csrf-token'] !== sess.csrf) return send(res, 403, { error: 'CSRF-Token fehlt oder ist ungültig' }), true;
    if (sess.role === 'viewer') return send(res, 403, { error: 'Nur Ansicht: keine Änderungen erlaubt' }), true;
  }
  return false;
}

async function netRoutes(req, res, p, m) {
  if (!p.startsWith('/api/network')) return false;
  if (m === 'GET' && p === '/api/network') return send(res, 200, networkStatus()), true;
  if (m === 'PUT' && p === '/api/network') {
    const b = (await readBody(req)) || {};
    const next = { ...netCfg };
    for (const k of ['enabled', 'port', 'hosts', 'mdns', 'mdns_name', 'session_hours']) if (k in b) next[k] = b[k];
    const e = [];
    if (next.enabled && !next.password_set) e.push('network.enabled: erst ein Administrator-Passwort setzen');
    if (!(next.port >= 1024 && next.port <= 65535)) e.push('network.port: 1024..65535 erwartet');
    if (next.port === PORT) e.push('network.port: darf nicht der lokale API-Port sein');
    if (!(next.session_hours >= 1 && next.session_hours <= 168)) e.push('network.session_hours: 1..168 erwartet');
    if (next.mdns && !/^[a-z0-9-]{1,63}$/.test(String(next.mdns_name).toLowerCase())) e.push('network.mdns_name: nur Buchstaben, Ziffern und Bindestrich');
    if (e.length) return send(res, 422, { errors: e }), true;
    if (netCfg.enabled && !next.enabled) sessions.clear();
    next.hosts = (next.hosts || []).map((h) => String(h).trim().toLowerCase()).filter(Boolean);
    netCfg = next;
    return send(res, 200, { ok: true }), true;
  }
  if (m === 'POST' && p === '/api/network/password') {
    const b = (await readBody(req)) || {};
    const role = b.role;
    if (role !== 'admin' && role !== 'viewer') return send(res, 422, { errors: ['role muss admin oder viewer sein'] }), true;
    if ([...(b.password || '')].length < 10) return send(res, 422, { errors: ['Das Passwort braucht mindestens 10 Zeichen'] }), true;
    if (role === 'viewer' && !netCfg.password_set) return send(res, 422, { errors: ['Zuerst das Administrator-Passwort setzen'] }), true;
    const other = role === 'admin' ? (netCfg.viewer_password_set ? PASSWORDS.viewer : null) : PASSWORDS.admin;
    if (b.password === other) return send(res, 422, { errors: ['Administrator- und Nur-Ansicht-Passwort müssen verschieden sein'] }), true;
    PASSWORDS[role] = b.password;
    if (role === 'admin') netCfg.password_set = true; else netCfg.viewer_password_set = true;
    for (const [id, s] of sessions) if (s.role === role) sessions.delete(id);
    return send(res, 200, { ok: true }), true;
  }
  if (m === 'DELETE' && p === '/api/network/password/viewer') {
    netCfg.viewer_password_set = false;
    for (const [id, s] of sessions) if (s.role === 'viewer') sessions.delete(id);
    return send(res, 200, { ok: true }), true;
  }
  if (m === 'DELETE' && p === '/api/network/sessions') { const n = sessions.size; sessions.clear(); return send(res, 200, { ok: true, revoked: n }), true; }
  const r = p.match(/^\/api\/network\/sessions\/([^/]+)$/);
  if (m === 'DELETE' && r) {
    const id = [...sessions.keys()].find((k) => k.startsWith(r[1]));
    if (!id) return send(res, 404, { error: 'Sitzung nicht gefunden' }), true;
    sessions.delete(id);
    return send(res, 200, { ok: true }), true;
  }
  return false;
}
const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x');
  const p = url.pathname;
  const m = req.method;
  try {
    const qm = url.searchParams.get('mode');
    if (m === 'GET' && !p.startsWith('/api/') && MODES.includes(qm)) {
      res.writeHead(302, { Location: p, 'Set-Cookie': `mockmode=${qm}; Path=/` });
      return res.end();
    }
    if (await netGate(req, res, p, m)) return;
    if (await netRoutes(req, res, p, m)) return;
    if (m === 'GET' && p === '/api/version') return send(res, 200, { name: 'goxlr-bridge', version: '0.1.0-mock', api_version: 1, schema_version: 1 });
    if (m === 'GET' && p === '/api/state') return send(res, 200, snapshot());
    if (m === 'GET' && p === '/api/matrix') return send(res, 200, matrix);
    if (m === 'GET' && p === '/api/belegung') {
    const io = config.device.io;
    const copy = io.line_out.mode === 'headphones';
    const routing = { mic: ['chat_mic'], system: copy ? ['headphones', 'line_out'] : ['headphones'] };
    if (io.line_in.enabled) routing.line_in = ['broadcast', ...(io.line_in.monitor ? ['headphones'] : [])];
    if (io.console.enabled) routing.console = ['sampler', ...(io.console.monitor ? ['headphones'] : [])];
    const sim = !!config.display.level_sim;
    const rows = [
      { device: 'System (GoXLR)', channel: 'system', direction: 'PC -> GoXLR', usage: 'Wave-Link-Monitor -> Kopfhörer' + (copy ? ' + Line Out' : ''), active: true },
      ...['Game', 'Chat', 'Music', 'Sample'].map((d, i) => ({ device: d + ' (GoXLR)', channel: d.toLowerCase(), direction: 'PC -> GoXLR', usage: 'Fader ' + (i + 1) + ': ' + (sim ? 'Ersatzsignal der Pegelanzeige' : 'kein Signal') + '; nirgendwohin geroutet', active: sim })),
      { device: 'Chat Mic (GoXLR)', channel: 'mic', direction: 'GoXLR -> PC', usage: 'Mikrofon', active: true },
      { device: 'Broadcast Stream Mix (GoXLR)', channel: 'line_in', direction: 'GoXLR -> PC', usage: 'Line In', active: io.line_in.enabled },
      { device: 'Sampler (GoXLR)', channel: 'console', direction: 'GoXLR -> PC', usage: 'Console (optisch)', active: io.console.enabled },
      { device: 'Line Out (Buchse)', channel: 'line_out', direction: 'GoXLR -> Gerät', usage: copy ? 'Kopie des Kopfhörers' : 'aus', active: copy },
    ];
    return send(res, 200, { rows, routing });
  }
  if (m === 'GET' && p === '/api/groups') return send(res, 200, config.groups.map(({ id, name, kind, color }) => ({ id, name, kind, color })));
    if (m === 'GET' && p === '/api/config') return send(res, 200, masked());
    if (m === 'GET' && p === '/api/config/export')
      return send(res, 200, Buffer.from(JSON.stringify(masked(), null, 2)), { 'Content-Type': 'application/json', 'Content-Disposition': 'attachment; filename="goxlr-bridge-config.json"' });
    if (m === 'PUT' && p === '/api/config') {
      const body = await readBody(req);
      if (!body) return send(res, 400, { error: 'Ungültiges JSON' });
      const errors = validate(body);
      if (errors.length) return send(res, 422, { errors });
      const token = body.api?.token === '***' ? TOKEN : body.api?.token;
      const now = new Date();
      const stamp = now.toISOString().replace(/[-:]/g, '').replace('T', '-').slice(0, 15);
      backups.push({ name: `config-${stamp}.json`, time: now.toISOString(), size: JSON.stringify(config).length });
      config = { ...body, api: { ...body.api, token }, monitoring: { ...body.monitoring, mode: config.monitoring.mode } };
      log('info', 'Konfiguration gespeichert');
      broadcast({ type: 'config_changed' });
      return send(res, 200, masked());
    }
    if (m === 'GET' && p === '/api/actions') return send(res, 200, ACTIONS);
    if (m === 'POST' && p === '/api/power/simulate') return send(res, 200, { ok: true, dark: false });
    if (m === 'POST' && p === '/api/target/state') {
      const body = await readBody(req);
      return send(res, 200, { states: (body.targets ?? []).map((_t, i) => ({ state: ['unmuted', 'muted', 'mixed'][i % 3], all: false, level: 0.8 })) });
    }
    if (m === 'POST' && p === '/api/actions') {
      const body = await readBody(req);
      try { runAction(body); } catch (e) { return send(res, 422, { errors: [e.message] }); }
      broadcast({ type: 'state', data: snapshot() });
      return send(res, 200, { ok: true });
    }
    if (m === 'GET' && p === '/api/backups') return send(res, 200, [...backups].reverse());
    let r;
    if (m === 'POST' && (r = p.match(/^\/api\/backups\/([^/]+)\/restore$/))) {
      const name = decodeURIComponent(r[1]);
      if (!backups.some((b) => b.name === name)) return send(res, 404, { error: 'Backup nicht gefunden' });
      log('warn', `Backup ${name} wiederhergestellt`);
      broadcast({ type: 'config_changed' });
      return send(res, 200, { ok: true });
    }
    if (m === 'POST' && p === '/api/device/apply') { log('info', 'GoXLR-Konfiguration neu geschrieben'); return send(res, 200, { ok: true }); }
    if (m === 'GET' && p === '/api/logs') return send(res, 200, logs.slice(-Number(url.searchParams.get('limit') || 200)));
    if (m === 'GET' && p === '/api/streamdeck')
      return send(res, 200, { token: TOKEN, clients: snapshot().connections.streamdeck_clients, plugin_available: true, plugin_url: '/api/streamdeck/plugin' });
    if (m === 'GET' && p === '/api/streamdeck/plugin')
      return send(res, 200, Buffer.from('PK mock'), { 'Content-Disposition': 'attachment; filename="goxlr-bridge.streamDeckPlugin"' });
    if (m === 'GET' && p === '/api/system') return send(res, 200, { version: '0.1.0-mock', config_path: 'C:\\Users\\mock\\AppData\\Roaming\\goxlr-bridge\\config.json', autostart: { enabled: autostart } });
    if (m === 'POST' && p === '/api/system/autostart') {
      const body = await readBody(req);
      autostart = !!body?.enabled;
      log('info', `Autostart ${autostart ? 'an' : 'aus'}`);
      return send(res, 200, { ok: true });
    }
    if (p === '/api/lighting/test') {
      return send(res, 200, m === 'POST' ? { ok: true, seconds: 10 } : { ok: true });
    }
    if (m === 'GET' && p === '/api/latency') return send(res, 200, mockLatency());
    if (m === 'POST' && p === '/api/latency') return send(res, 200, mockLatency());
    if (m === 'POST' && p === '/api/led/test') {
      const body = await readBody(req);
      const errors = body ? validateLed(body.led) : ['Ungültiges JSON'];
      if (body && !(Number.isInteger(body.slot) && body.slot >= 0 && body.slot <= 3)) errors.push('slot: 0..3 erwartet');
      if (errors.length) return send(res, 422, { errors });
      clearTimeout(ledTestTimer);
      ledTest = { slot: body.slot, led: body.led };
      ledTestTimer = setTimeout(() => { ledTest = null; }, 12000);
      log('info', `LED-Test Slot ${body.slot + 1}${body.sweep ? ' mit Fahrt' : ''}`);
      return send(res, 200, { ok: true });
    }
    if (m === 'DELETE' && p === '/api/led/test') { clearTimeout(ledTestTimer); ledTest = null; return send(res, 200, { ok: true }); }
    if (m === 'GET' && !p.startsWith('/api/')) {
      const root = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
      let f = normalize(join(root, p === '/' ? 'index.html' : p));
      if (!f.startsWith(root) || !existsSync(f)) f = join(root, 'index.html');
      if (existsSync(f)) {
        const types = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.json': 'application/json' };
        res.writeHead(200, { 'Content-Type': types[extname(f)] ?? 'application/octet-stream' });
        return res.end(readFileSync(f));
      }
    }
    send(res, 404, { error: 'Nicht gefunden' });
  } catch (e) {
    send(res, 500, { error: String(e) });
  }
});

const wss = new WebSocketServer({
  server,
  path: '/api/ws',
  verifyClient: (info) => modeOf(info.req) === 'local' || !!sessionOf(info.req),
});
wss.on('connection', (ws, req) => {
  const c = { ws, sd: false, viewer: modeOf(req) === 'lan-viewer' };
  clients.add(c);
  ws.send(JSON.stringify({ type: 'state', data: snapshot() }));
  ws.on('message', (raw) => {
    let msg; try { msg = JSON.parse(String(raw)); } catch { return; }
    if (msg.type === 'hello' && msg.client === 'streamdeck') c.sd = true;
    if (msg.type === 'action') {
      let ok = true, error = null;
      if (c.viewer) { ws.send(JSON.stringify({ type: 'action_result', id: msg.id, ok: false, error: 'Nur Ansicht' })); return; }
      try { runAction(msg.action); } catch (e) { ok = false; error = e.message; }
      ws.send(JSON.stringify({ type: 'action_result', id: msg.id, ok, error }));
    }
  });
  ws.on('close', () => clients.delete(c));
});

// Simulation: Fader wandern, Mikrofon-Pegel, gelegentlich Tastendruck.
let tick = 0;
setInterval(() => {
  tick++;
  micLevel = Math.max(0, Math.min(100, micLevel + (Math.random() - 0.5) * 30));
  const ti = Math.floor(tick / 40) % 4;
  for (let i = 0; i < 4; i++) touched[i] = i === ti && tick % 40 < 15;
  if (touched[ti]) faders[ti] = Math.max(0, Math.min(255, faders[ti] + Math.round((Math.random() - 0.5) * 30)));
  pressed = tick % 60 < 8 ? ['Fader2Mute'] : tick % 90 > 80 ? ['Bleep'] : [];
  broadcast({ type: 'state', data: snapshot() });
}, 150);
setInterval(() => log(Math.random() < 0.9 ? 'info' : 'warn', Math.random() < 0.5 ? 'Wave Link: Pegel aktualisiert' : 'GoXLR: Fader-Position gelesen'), 4000);
log('info', 'Mock-Bridge gestartet');
log('warn', 'Wave Link: Verbindung kurz unterbrochen, verbinde neu');
log('warn', 'GoXLR: Fader 3 antwortet verzögert');
log('error', 'LED-Schreibvorgang fehlgeschlagen (Wiederholung folgt)');

server.listen(PORT, '127.0.0.1', () => console.log(`Mock-Bridge auf http://127.0.0.1:${PORT}`));
