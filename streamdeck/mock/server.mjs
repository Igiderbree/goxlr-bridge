// Mock der goxlr-bridge-API (API.md) fuer Plugin-Tests. Start: node mock/server.mjs
// Test-Endpunkt POST /api/_mock {"monitoring":{...}} setzt Monitoring-Felder (z. B. resolved:false).
// Umgebung: MOCK_PORT (47800), MOCK_TOKEN (testtoken)
import http from "node:http";
import { WebSocketServer } from "ws";

const PORT = Number(process.env.MOCK_PORT ?? 47800);
const TOKEN = process.env.MOCK_TOKEN ?? "testtoken";

const mkSlots = (names) =>
	names.map((n) => ({ name: n, channel: n ? "ch_" + n : null, mix: "mix1", color: "#3B82F6", curve: { type: "linear" }, min: 0, max: 1 }));
const groups = [
	{ id: "g1", name: "Personal Mix", kind: "mix", color: "#3B82F6", alt: "g2", slots: mkSlots(["Chat", "Musik", "Spiel", "System"]) },
	{ id: "g2", name: "Personal Mix Zeilen", kind: "channel", color: "#10B981", alt: "g1", slots: mkSlots(["Mix A", "Mix B", "Mix C", ""]) },
	{ id: "g3", name: "Stream", kind: "free", color: "#F59E0B", alt: null, slots: mkSlots(["Mic", "Browser", "", ""]) }
];
const actions = [
	{ type: "noop", label: "Nichts", params: [] },
	{ type: "group.select", label: "Gruppe waehlen", params: [{ name: "id", kind: "group" }] },
	{ type: "group.next", label: "Naechste Gruppe", params: [] },
	{ type: "group.prev", label: "Vorherige Gruppe", params: [] },
	{ type: "view.toggle", label: "Ansicht umschalten", params: [] },
	{ type: "slot.mute.toggle", label: "Slot stumm umschalten", params: [{ name: "slot", kind: "slot" }] },
	{ type: "slot.mute.set", label: "Slot stumm setzen", params: [{ name: "slot", kind: "slot" }, { name: "muted", kind: "bool" }] },
	{ type: "slot.level.set", label: "Slot-Pegel setzen", params: [{ name: "slot", kind: "slot" }, { name: "value", kind: "number", min: 0, max: 1 }] },
	{ type: "slot.level.step", label: "Slot-Pegel aendern", params: [{ name: "slot", kind: "slot" }, { name: "delta", kind: "number", min: -1, max: 1 }] },
	{ type: "monitoring.mode", label: "Monitoring-Modus", params: [{ name: "mode", kind: "choice", options: ["direct", "wavelink", "toggle"] }] },
	{ type: "device.reapply", label: "GoXLR neu schreiben", params: [] },
	{ type: "config.reload", label: "Konfiguration neu laden", params: [] }
];

let active = "g1";
const slotRt = [0, 1, 2, 3].map((i) => ({ level: 0.5 + i * 0.1, muted: false }));
let sdClients = 0;
const monitoring = { mode: "wavelink", resolved: true, cell_present: true, user_mute: false, level: 0.5, volume: 128, trim_db: 0, mic_channel: "Chat Mic", monitor_mix: "Personal Mix" };

function snapshot() {
	const g = groups.find((x) => x.id === active);
	return {
		connections: { goxlr: "connected", wavelink: "connected", streamdeck_clients: sdClients },
		goxlr: { firmware: "mock", serial: "MOCK", mic_level: 12 },
		monitoring: { ...monitoring },
		active_group: active,
		slots: g.slots.map((s, i) => ({
			index: i,
			name: s.name || null,
			color: s.color,
			target: s.channel ? { kind: "cell", channel: s.channel, mix: s.mix } : null,
			level: s.channel ? slotRt[i].level : null,
			fader: Math.round(slotRt[i].level * 255),
			muted: s.channel ? slotRt[i].muted : false,
			touched: false
		})),
		buttons_pressed: [],
		matrix: { channels: [], mixes: [] }
	};
}

const wss = new WebSocketServer({ noServer: true });
const broadcast = () => {
	const m = JSON.stringify({ type: "state", data: snapshot() });
	for (const c of wss.clients) if (c.readyState === 1) c.send(m);
};

function apply(a) {
	const idx = groups.findIndex((g) => g.id === active);
	switch (a.type) {
		case "noop":
		case "device.reapply":
		case "config.reload":
			return null;
		case "monitoring.mode":
			if (a.mode === "toggle") monitoring.mode = monitoring.mode === "direct" ? "wavelink" : "direct";
			else if (a.mode === "direct" || a.mode === "wavelink") monitoring.mode = a.mode;
			else return "mode ungueltig";
			return null;
		case "group.select":
			if (!groups.some((g) => g.id === a.id)) return "unbekannte Gruppe";
			active = a.id;
			return null;
		case "group.next":
			active = groups[(idx + 1) % groups.length].id;
			return null;
		case "group.prev":
			active = groups[(idx + groups.length - 1) % groups.length].id;
			return null;
		case "view.toggle": {
			const alt = groups[idx].alt;
			if (alt) active = alt;
			return null;
		}
		case "slot.mute.toggle":
		case "slot.mute.set":
		case "slot.level.set":
		case "slot.level.step": {
			if (!Number.isInteger(a.slot) || a.slot < 0 || a.slot > 3) return "slot ungueltig";
			const s = slotRt[a.slot];
			if (a.type === "slot.mute.toggle") s.muted = !s.muted;
			else if (a.type === "slot.mute.set") s.muted = !!a.muted;
			else if (a.type === "slot.level.set") s.level = Math.max(0, Math.min(1, Number(a.value)));
			else s.level = Math.max(0, Math.min(1, s.level + Number(a.delta)));
			return null;
		}
		default:
			return "unbekannte Action";
	}
}

function authorized(req, url) {
	const host = req.headers.host ?? "";
	if (host !== `127.0.0.1:${PORT}` && host !== `localhost:${PORT}`) return 403;
	const origin = req.headers.origin;
	if (origin && origin !== `http://127.0.0.1:${PORT}` && origin !== `http://localhost:${PORT}`) return 403;
	const bearer = (req.headers.authorization ?? "").replace(/^Bearer\s+/i, "");
	if (bearer === TOKEN || url.searchParams.get("token") === TOKEN) return 200;
	return 401;
}

const send = (res, code, body) => {
	res.writeHead(code, { "Content-Type": "application/json" });
	res.end(JSON.stringify(body));
};

const server = http.createServer((req, res) => {
	const url = new URL(req.url, `http://${req.headers.host ?? "127.0.0.1"}`);
	if (!url.pathname.startsWith("/api/")) return send(res, 404, { error: "nicht gefunden" });
	const st = authorized(req, url);
	if (st !== 200) return send(res, st, { error: st === 401 ? "nicht autorisiert" : "verboten" });
	if (req.method === "GET" && url.pathname === "/api/version") return send(res, 200, { name: "goxlr-bridge", version: "mock", api_version: 1, schema_version: 1 });
	if (req.method === "GET" && url.pathname === "/api/state") return send(res, 200, snapshot());
	if (req.method === "GET" && url.pathname === "/api/groups") return send(res, 200, groups.map(({ id, name, kind, color, alt }) => ({ id, name, kind, color, alt })));
	if (req.method === "GET" && url.pathname === "/api/actions") return send(res, 200, actions);
	if (req.method === "POST" && url.pathname === "/api/_mock") {
		let body = "";
		req.on("data", (c) => (body += c));
		req.on("end", () => {
			try {
				Object.assign(monitoring, JSON.parse(body).monitoring ?? {});
				send(res, 200, { ok: true });
				broadcast();
			} catch {
				send(res, 400, { error: "ungueltiges JSON" });
			}
		});
		return;
	}
	if (req.method === "POST" && url.pathname === "/api/actions") {
		let body = "";
		req.on("data", (c) => (body += c));
		req.on("end", () => {
			try {
				const err = apply(JSON.parse(body));
				if (err) return send(res, 422, { errors: [err] });
				send(res, 200, { ok: true });
				broadcast();
			} catch {
				send(res, 400, { error: "ungueltiges JSON" });
			}
		});
		return;
	}
	send(res, 404, { error: "nicht gefunden" });
});

server.on("upgrade", (req, socket, head) => {
	const url = new URL(req.url, `http://${req.headers.host ?? "127.0.0.1"}`);
	const st = url.pathname === "/api/ws" ? authorized(req, url) : 404;
	if (st !== 200) {
		socket.write(`HTTP/1.1 ${st} Error\r\nConnection: close\r\n\r\n`);
		return socket.destroy();
	}
	wss.handleUpgrade(req, socket, head, (ws) => {
		ws.isSd = false;
		ws.send(JSON.stringify({ type: "state", data: snapshot() }));
		ws.on("message", (raw) => {
			let m;
			try {
				m = JSON.parse(String(raw));
			} catch {
				return;
			}
			if (m.type === "hello" && m.client === "streamdeck" && !ws.isSd) {
				ws.isSd = true;
				sdClients++;
				broadcast();
			} else if (m.type === "action") {
				const err = apply(m.action ?? {});
				ws.send(JSON.stringify({ type: "action_result", id: m.id, ok: !err, error: err }));
				broadcast();
			}
		});
		ws.on("close", () => {
			if (ws.isSd) {
				sdClients--;
				broadcast();
			}
		});
	});
});

server.listen(PORT, "127.0.0.1", () => console.log(`Mock-API auf http://127.0.0.1:${PORT} (Token: ${TOKEN})`));
