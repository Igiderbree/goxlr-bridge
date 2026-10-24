// Mock der goxlr-bridge-API (API.md, api_version 1) fuer die Entwicklung der Weboberflaeche.
// Start: node mock/server.mjs   (Port 47800, nur Loopback)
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
    routing: { mic: ['chat_mic'], system: ['headphones'], music: ['headphones', 'broadcast'], chat: ['headphones'] },
    volumes: { system: 255, mic: 255, headphones: 100 },
    faders: ['line_in', 'console', 'sample', 'music'],
    neutral_effects: true,
  },
  display: {
    brightness: 80, scribble: 'name', fader_led_swap: false,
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
    return { index: i, name, color: s.color ?? g.color, target, level: s.min + y * (s.max - s.min), fader: faders[i], muted: !!muted[i], touched: touched[i], led: ledFor(g, s, i, s.min + y * (s.max - s.min)) };
  });
  return {
    connections: { goxlr: 'connected', wavelink: 'connected', streamdeck_clients: [...clients].filter((c) => c.sd).length },
    goxlr: { firmware: '1.4.3 (build 110)', serial: 'S210806377CQK', mic_level: Math.round(micLevel) },
    monitoring: monitoringState(),
    active_group: config.active_group,
    slots,
    buttons_pressed: pressed,
    matrix,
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

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x');
  const p = url.pathname;
  const m = req.method;
  try {
    if (m === 'GET' && p === '/api/version') return send(res, 200, { name: 'goxlr-bridge', version: '0.1.0-mock', api_version: 1, schema_version: 1 });
    if (m === 'GET' && p === '/api/state') return send(res, 200, snapshot());
    if (m === 'GET' && p === '/api/matrix') return send(res, 200, matrix);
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

const wss = new WebSocketServer({ server, path: '/api/ws' });
wss.on('connection', (ws) => {
  const c = { ws, sd: false };
  clients.add(c);
  ws.send(JSON.stringify({ type: 'state', data: snapshot() }));
  ws.on('message', (raw) => {
    let msg; try { msg = JSON.parse(String(raw)); } catch { return; }
    if (msg.type === 'hello' && msg.client === 'streamdeck') c.sd = true;
    if (msg.type === 'action') {
      let ok = true, error = null;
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
