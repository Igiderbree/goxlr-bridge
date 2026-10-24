import type { ConnState, GroupInfo, Snapshot } from "./types.js";

export type KeyStatus = "active" | "inactive" | "dimmed" | "direct" | "wavelink" | "neutral" | "disconnected";

export interface KeyView {
	title: string;
	subtitle?: string;
	status: KeyStatus;
	color?: string | null;
	glyph?: "prev" | "next" | "toggle" | "group" | "monitor";
}

const HEX = /^#[0-9a-fA-F]{6}$/;
export const safeColor = (c: unknown, fallback: string): string => (typeof c === "string" && HEX.test(c) ? c : fallback);

/** Bricht Text auf maximal `lines` Zeilen mit je `max` Zeichen um, kuerzt mit Punkt. */
export function wrapText(text: string, max = 9, lines = 2): string[] {
	const words = text.trim().split(/\s+/).filter(Boolean);
	const out: string[] = [];
	let cur = "";
	for (const w of words) {
		let word = w;
		while (word.length > max) {
			if (cur) {
				out.push(cur);
				cur = "";
			}
			out.push(word.slice(0, max));
			word = word.slice(max);
		}
		if (!cur) cur = word;
		else if ((cur + " " + word).length <= max) cur += " " + word;
		else {
			out.push(cur);
			cur = word;
		}
	}
	if (cur) out.push(cur);
	if (out.length > lines) {
		const kept = out.slice(0, lines);
		kept[lines - 1] = out.slice(lines - 1).join(" ").slice(0, max - 1) + ".";
		return kept;
	}
	return out;
}

export function groupKeyView(connected: boolean, groups: GroupInfo[], groupId: string | undefined, snap?: Snapshot): KeyView {
	const g = groups.find((x) => x.id === groupId);
	const title = g?.name ?? (groupId ? groupId : "Gruppe waehlen");
	if (!connected) return { title, status: "disconnected", glyph: "group" };
	const active = !!groupId && snap?.active_group === groupId;
	return { title, subtitle: active ? "aktiv" : undefined, status: active ? "active" : "inactive", color: g?.color, glyph: "group" };
}

export function slotIndex(v: unknown): number {
	const n = typeof v === "string" ? Number.parseInt(v, 10) : typeof v === "number" ? v : 0;
	return Number.isInteger(n) && n >= 0 && n <= 3 ? n : 0;
}

export function simpleKeyView(connected: boolean, title: string, glyph: KeyView["glyph"], subtitle?: string): KeyView {
	return { title, subtitle, status: connected ? "neutral" : "disconnected", glyph };
}

export interface DialView {
	title: string;
	value: string;
	indicator: number;
}

export function dialView(connected: boolean, slot: unknown, snap?: Snapshot): DialView {
	const i = slotIndex(slot);
	const s = snap?.slots?.[i];
	const title = s?.name && s.name.trim() ? s.name : `Slot ${i + 1}`;
	if (!connected) return { title, value: "getrennt", indicator: 0 };
	if (!s || s.level === null) return { title, value: "leer", indicator: 0 };
	const pct = Math.round(Math.max(0, Math.min(1, s.level)) * 100);
	return { title, value: s.muted ? "stumm" : `${pct} %`, indicator: pct };
}

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** Schlichtes SVG (72x72 Koordinaten, ohne Verlaeufe) als data-URI. */
export function renderKeySvg(v: KeyView): string {
	const accent = safeColor(v.color, "#3B82F6");
	let bg = "#1f2430";
	let fg = "#ffffff";
	let sub = "#9aa3b2";
	let bar = accent;
	switch (v.status) {
		case "active":
			bg = accent;
			bar = "#ffffff";
			sub = "#ffffff";
			break;
			case "direct":
				bg = "#115e59";
				bar = "#5eead4";
				sub = "#ccfbf1";
				break;
			case "wavelink":
				bg = "#3730a3";
				bar = "#a5b4fc";
				sub = "#e0e7ff";
				break;
			case "dimmed":
				bg = "#181b22";
				fg = "#6b7280";
				sub = "#566070";
				bar = "#3b4250";
				break;
		case "disconnected":
			bg = "#2b2b2b";
			fg = "#777777";
			sub = "#666666";
			bar = "#555555";
			break;
		default:
	}
	const lines = wrapText(v.title, 9, v.subtitle ? 2 : 3);
	const size = lines.length > 2 ? 12 : 14;
	const lh = size + 2;
	const subH = v.subtitle ? 14 : 0;
	const total = lines.length * lh + subH;
	let y = 36 - total / 2 + size;
	let body = "";
	for (const l of lines) {
		body += `<text x="36" y="${y}" font-family="Arial, sans-serif" font-size="${size}" font-weight="bold" fill="${fg}" text-anchor="middle">${esc(l)}</text>`;
		y += lh;
	}
	if (v.subtitle) body += `<text x="36" y="${y + 1}" font-family="Arial, sans-serif" font-size="11" fill="${sub}" text-anchor="middle">${esc(v.subtitle)}</text>`;
	let extra = `<rect x="0" y="0" width="72" height="5" fill="${bar}"/>`;
	if (v.glyph === "prev") extra += `<path d="M30 60 L40 54 L40 66 Z" fill="${sub}"/>`;
	if (v.glyph === "next") extra += `<path d="M42 60 L32 54 L32 66 Z" fill="${sub}"/>`;
	if (v.status === "disconnected") extra += `<line x1="8" y1="64" x2="64" y2="8" stroke="#888888" stroke-width="4"/>`;
	const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 72 72"><rect width="72" height="72" fill="${bg}"/>${extra}${body}</svg>`;
	return `data:image/svg+xml;charset=utf8,${encodeURIComponent(svg)}`;
}

/** Ansicht-Taste: ohne Alt-Gruppe der aktiven Gruppe gedimmt. */
export function viewToggleKeyView(connected: boolean, groups: GroupInfo[], label: string, snap?: Snapshot): KeyView {
	if (!connected) return { title: label, status: "disconnected", glyph: "toggle" };
	const g = groups.find((x) => x.id === snap?.active_group);
	if (!g?.alt) return { title: label, subtitle: "keine Alt-Gruppe", status: "dimmed", glyph: "toggle" };
	return { title: label, status: "neutral", glyph: "toggle" };
}

export type MonitoringPress = "toggle" | "direct" | "wavelink";

export function monitoringPress(v: unknown): MonitoringPress {
	return v === "direct" || v === "wavelink" ? v : "toggle";
}

export function monitoringKeyView(connected: boolean, snap?: Snapshot): KeyView {
	if (!connected) return { title: "Monitoring", status: "disconnected", glyph: "monitor" };
	const m = snap?.monitoring;
	if (!m || m.resolved !== true || (m.mode !== "direct" && m.mode !== "wavelink")) {
		return { title: "Monitoring", subtitle: "nicht eingerichtet", status: "dimmed", glyph: "monitor" };
	}
	return m.mode === "direct"
		? { title: "Direct", subtitle: "Monitoring", status: "direct", glyph: "monitor" }
		: { title: "Wave Link", subtitle: "Monitoring", status: "wavelink", glyph: "monitor" };
}

export interface ServiceView {
	name: string;
	state: ConnState;
	text: string;
}

export interface BridgeStatusView {
	connected: boolean;
	services: ServiceView[];
	clients: number;
}

const STATE_TEXT: Record<ConnState, string> = { connected: "verbunden", connecting: "verbindet", disconnected: "getrennt" };

export function bridgeStatusView(connected: boolean, snap?: Snapshot): BridgeStatusView {
	const state = (s: ConnState | undefined): ConnState => (s === "connected" || s === "disconnected" ? s : "connecting");
	const mk = (name: string, s: ConnState | undefined): ServiceView => {
		const st = state(s);
		return { name, state: st, text: STATE_TEXT[st] };
	};
	return {
		connected,
		services: [mk("GoXLR", snap?.connections?.goxlr), mk("Wave Link", snap?.connections?.wavelink)],
		clients: snap?.connections?.streamdeck_clients ?? 0
	};
}

const DOT: Record<ConnState, string> = { connected: "#22c55e", connecting: "#eab308", disconnected: "#ef4444" };

/** SVG der Bridge-Status-Taste: Statuspunkt plus Text je Dienst, darunter die Client-Zahl. */
export function renderBridgeSvg(v: BridgeStatusView): string {
	if (!v.connected) return renderKeySvg({ title: "Bridge getrennt", status: "disconnected" });
	let body = "";
	let y = 22;
	for (const s of v.services) {
		body += `<circle cx="9" cy="${y - 4}" r="4" fill="${DOT[s.state]}"/>`;
		body += `<text x="17" y="${y}" font-family="Arial, sans-serif" font-size="11" font-weight="bold" fill="#ffffff">${esc(s.name)}</text>`;
		body += `<text x="17" y="${y + 11}" font-family="Arial, sans-serif" font-size="10" fill="#cbd5e1">${esc(s.text)}</text>`;
		y += 25;
	}
	body += `<text x="36" y="67" font-family="Arial, sans-serif" font-size="9" fill="#9aa3b2" text-anchor="middle">Clients: ${v.clients}</text>`;
	const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 72 72"><rect width="72" height="72" fill="#1f2430"/><rect x="0" y="0" width="72" height="5" fill="#3B82F6"/>${body}</svg>`;
	return `data:image/svg+xml;charset=utf8,${encodeURIComponent(svg)}`;
}
