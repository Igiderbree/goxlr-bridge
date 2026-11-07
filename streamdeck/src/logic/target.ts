// "Ziel steuern": Einstellungen des Property Inspectors -> Bridge-Action und Tastenbild. Rein, getestet.
import type { BridgeAction } from "./types.js";
import type { KeyView } from "./view.js";

export type TargetSettings = {
	kind?: string; // cell | row | column
	channel?: string;
	mix?: string;
	op?: string; // mute | set | step | toggle2
	mode?: string; // toggle | on | off | hold
	value?: string | number; // Prozent
	delta?: string | number; // Prozent
	a?: string | number; // Prozent
	b?: string | number; // Prozent
	longPress?: boolean;
	dialStep?: string | number; // Prozent je Rastung (Dial)
};

export type TargetStatus = { state?: "muted" | "unmuted" | "mixed"; all?: boolean; level?: number | null; error?: string };

export type Phase = "tap" | "down" | "up";

const num = (v: unknown, fallback: number): number => {
	const n = Number.parseFloat(String(v ?? "").replace(",", "."));
	return Number.isFinite(n) ? n : fallback;
};
const unit = (pct: unknown, fallback: number): number => Math.min(1, Math.max(0, num(pct, fallback) / 100));
const MODES = ["toggle", "on", "off", "hold"];

/** Das Ziel als Bridge-Objekt; null, solange Kanal/Mix fehlen. */
export function targetSel(s: TargetSettings): Record<string, string> | null {
	const ch = (s.channel ?? "").trim();
	const mx = (s.mix ?? "").trim();
	switch (s.kind ?? "cell") {
		case "row":
			return ch ? { kind: "row", channel: ch } : null;
		case "column":
			return mx ? { kind: "column", mix: mx } : null;
		default:
			return ch && mx ? { kind: "cell", channel: ch, mix: mx } : null;
	}
}

export function targetOp(s: TargetSettings): Record<string, unknown> {
	switch (s.op ?? "mute") {
		case "set":
			return { op: "set", value: unit(s.value, 100) };
		case "step": {
			const d = Math.max(-100, Math.min(100, num(s.delta, 5)));
			return { op: "step", delta: (d === 0 ? 5 : d) / 100 };
		}
		case "toggle2":
			return { op: "toggle2", a: unit(s.a, 100), b: unit(s.b, 30) };
		default:
			return { op: "mute", mode: MODES.includes(s.mode ?? "") ? s.mode : "toggle" };
	}
}

/** Braucht die Taste Drücken UND Loslassen (Halten, langes Drücken)? */
export function needsUpDown(s: TargetSettings): boolean {
	return (s.op ?? "mute") === "mute" && (s.mode === "hold" || !!s.longPress);
}

export function keyAction(s: TargetSettings, phase: Phase): BridgeAction | null {
	const target = targetSel(s);
	if (!target) return null;
	const a: BridgeAction = { type: "target", target, op: targetOp(s) };
	if (phase !== "tap") a.phase = phase;
	if ((s.op ?? "mute") === "mute" && s.longPress) a.long_press_all = true;
	return a;
}

/** Stream Deck +: Drehen = relativ ändern (Schritt je Rastung), Drücken = stumm umschalten. */
export function dialRotateAction(s: TargetSettings, ticks: number): BridgeAction | null {
	const target = targetSel(s);
	if (!target || ticks === 0) return null;
	const step = Math.min(50, Math.max(0.5, Math.abs(num(s.dialStep, 2))));
	const delta = Math.max(-1, Math.min(1, (ticks * step) / 100));
	return { type: "target", target, op: { op: "step", delta } };
}

export function dialPressAction(s: TargetSettings): BridgeAction | null {
	const target = targetSel(s);
	return target ? { type: "target", target, op: { op: "mute", mode: "toggle" } } : null;
}

export function targetLabel(s: TargetSettings): string {
	switch (s.kind ?? "cell") {
		case "row":
			return s.channel || "Kanal?";
		case "column":
			return s.mix || "Mix?";
		default:
			return s.channel && s.mix ? `${s.channel} ${s.mix}` : "Ziel waehlen";
	}
}

const pct = (v: number | null | undefined) => (v === null || v === undefined ? "–" : `${Math.round(v * 100)} %`);

export function targetKeyView(connected: boolean, s: TargetSettings, st: TargetStatus | undefined): KeyView {
	const title = targetLabel(s);
	if (!connected) return { title, status: "disconnected" };
	if (!targetSel(s)) return { title, subtitle: "Ziel fehlt", status: "dimmed" };
	if (!st || st.error) return { title, subtitle: st?.error ? "nicht gefunden" : "…", status: "dimmed" };
	const op = s.op ?? "mute";
	if (op === "mute") {
		if (st.all) return { title, subtitle: "ueberall stumm", status: "active", color: "#DC2626" };
		if (st.state === "muted") return { title, subtitle: "stumm", status: "active", color: "#DC2626" };
		if (st.state === "mixed") return { title, subtitle: "teilweise", status: "active", color: "#F59E0B" };
		return { title, subtitle: "laut", status: "inactive" };
	}
	const target = op === "set" ? unit(s.value, 100) : op === "toggle2" ? unit(s.b, 30) : null;
	const at = target !== null && st.level !== null && st.level !== undefined && Math.abs(st.level - target) < 0.02;
	const sub = st.state === "muted" ? `${pct(st.level)} stumm` : pct(st.level);
	return { title, subtitle: sub, status: at ? "active" : "inactive" };
}

export interface DialFeedback {
	title: string;
	value: string;
	indicator: number;
}

export function targetDialView(connected: boolean, s: TargetSettings, st: TargetStatus | undefined): DialFeedback {
	const title = targetLabel(s);
	if (!connected) return { title, value: "getrennt", indicator: 0 };
	if (!st || st.error || st.level === null || st.level === undefined) return { title, value: st?.error ? "nicht gefunden" : "–", indicator: 0 };
	return { title, value: st.state === "muted" ? "stumm" : pct(st.level), indicator: Math.round(st.level * 100) };
}

/** Vorlage „Mikrofon stumm“ (DECISIONS D31): Halten wie der Standard im Utility, oder Umschalten mit langem Druck = überall. */
export function micTemplate(micChannel: string, mode: "hold" | "toggle" = "hold"): TargetSettings {
	return { kind: "row", channel: micChannel, op: "mute", mode, longPress: mode === "toggle" };
}

/** Schlüssel für den Zustands-Cache je Ziel. */
export const statusKey = (s: TargetSettings): string => JSON.stringify(targetSel(s));
