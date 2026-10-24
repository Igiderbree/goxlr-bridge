import type { ActionDef, BridgeAction, GroupInfo, Snapshot } from "./types.js";

export type KeyStatus = "active" | "inactive" | "muted" | "unmuted" | "neutral" | "disconnected";

export interface KeyView {
	title: string;
	subtitle?: string;
	status: KeyStatus;
	color?: string | null;
	glyph?: "prev" | "next" | "toggle" | "mute" | "action" | "group";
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

export function slotKeyView(connected: boolean, slot: unknown, snap?: Snapshot): KeyView {
	const i = slotIndex(slot);
	const s = snap?.slots?.[i];
	const name = s?.name && s.name.trim() ? s.name : `Slot ${i + 1}`;
	if (!connected) return { title: name, status: "disconnected", glyph: "mute" };
	if (!s || s.level === null && !s.name) return { title: `Slot ${i + 1}`, subtitle: "leer", status: "neutral", glyph: "mute" };
	return { title: name, subtitle: s.muted ? "stumm" : "an", status: s.muted ? "muted" : "unmuted", color: s.color, glyph: "mute" };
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
		case "muted":
			bg = "#7f1d1d";
			bar = "#f87171";
			sub = "#fecaca";
			break;
		case "unmuted":
			bg = "#14532d";
			bar = "#4ade80";
			sub = "#bbf7d0";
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

/** Baut aus Settings (params als Strings/Booleans) eine typisierte Action laut Registry. */
export function buildAction(defs: ActionDef[], type: string | undefined, raw: Record<string, unknown> | undefined): BridgeAction | null {
	if (!type) return null;
	const def = defs.find((d) => d.type === type);
	const out: BridgeAction = { type };
	for (const p of def?.params ?? []) {
		const v = raw?.[p.name];
		switch (p.kind) {
			case "slot":
				out[p.name] = slotIndex(v);
				break;
			case "bool":
				out[p.name] = v === true || v === "true";
				break;
			case "number": {
				let n = typeof v === "number" ? v : Number.parseFloat(String(v ?? "").replace(",", "."));
				if (!Number.isFinite(n)) n = p.min ?? 0;
				if (p.min !== undefined) n = Math.max(p.min, n);
				if (p.max !== undefined) n = Math.min(p.max, n);
				out[p.name] = n;
				break;
			}
			default:
				out[p.name] = typeof v === "string" ? v : "";
		}
	}
	return out;
}

