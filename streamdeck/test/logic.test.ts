import { describe, expect, it } from "vitest";
import { backoffDelay } from "../src/logic/backoff";
import { authHeaders, httpUrl, normalizePort, wsUrl } from "../src/logic/url";
import { buildAction, dialView, groupKeyView, renderKeySvg, slotKeyView, wrapText } from "../src/logic/view";
import type { ActionDef, Snapshot } from "../src/logic/types";

describe("url", () => {
	it("Port-Normalisierung", () => {
		expect(normalizePort(undefined)).toBe(47800);
		expect(normalizePort("48000")).toBe(48000);
		expect(normalizePort("abc")).toBe(47800);
		expect(normalizePort(70000)).toBe(47800);
	});
	it("WebSocket-URL mit Token", () => {
		expect(wsUrl(47800, "a b")).toBe("ws://127.0.0.1:47800/api/ws?token=a%20b");
		expect(wsUrl("", "")).toBe("ws://127.0.0.1:47800/api/ws");
	});
	it("HTTP-URL und Header", () => {
		expect(httpUrl(1234, "api/groups")).toBe("http://127.0.0.1:1234/api/groups");
		expect(httpUrl(1234, "/api/groups", "t")).toBe("http://127.0.0.1:1234/api/groups?token=t");
		expect(authHeaders(" tok ")).toEqual({ Authorization: "Bearer tok" });
		expect(authHeaders("", true)).toEqual({ "Content-Type": "application/json" });
	});
});

describe("backoff", () => {
	it("waechst exponentiell und ist gedeckelt", () => {
		const z = () => 0;
		expect([0, 1, 2, 3].map((a) => backoffDelay(a, {}, z))).toEqual([500, 1000, 2000, 4000]);
		expect(backoffDelay(20, {}, z)).toBe(15000);
	});
	it("Jitter bleibt im Rahmen", () => {
		expect(backoffDelay(0, { jitter: 0.2 }, () => 1)).toBe(600);
	});
});

const snap: Snapshot = {
	active_group: "g1",
	slots: [
		{ index: 0, name: "Chat", color: "#3B82F6", target: {}, level: 0.82, muted: false },
		{ index: 1, name: "Musik", color: null, target: {}, level: 0.5, muted: true },
		{ index: 2, name: null, color: null, target: null, level: null, muted: false },
		{ index: 3, name: null, color: null, target: null, level: null, muted: false }
	]
};

describe("Zustand -> Ansicht", () => {
	const groups = [{ id: "g1", name: "Personal Mix" }, { id: "g2", name: "Stream" }];
	it("Gruppe aktiv/inaktiv/getrennt", () => {
		expect(groupKeyView(true, groups, "g1", snap)).toMatchObject({ title: "Personal Mix", subtitle: "aktiv", status: "active" });
		expect(groupKeyView(true, groups, "g2", snap)).toMatchObject({ status: "inactive", subtitle: undefined });
		expect(groupKeyView(false, groups, "g2", snap).status).toBe("disconnected");
	});
	it("Slot-Mute", () => {
		expect(slotKeyView(true, "0", snap)).toMatchObject({ title: "Chat", status: "unmuted" });
		expect(slotKeyView(true, 1, snap)).toMatchObject({ title: "Musik", status: "muted", subtitle: "stumm" });
		expect(slotKeyView(true, 2, snap)).toMatchObject({ title: "Slot 3", status: "neutral" });
		expect(slotKeyView(false, 0, snap).status).toBe("disconnected");
	});
	it("Dial", () => {
		expect(dialView(true, 0, snap)).toEqual({ title: "Chat", value: "82 %", indicator: 82 });
		expect(dialView(true, 1, snap).value).toBe("stumm");
		expect(dialView(false, 0, snap).value).toBe("getrennt");
	});
	it("Umbruch und SVG", () => {
		expect(wrapText("Personal Mix Zeilen", 9, 2)).toEqual(["Personal", "Mix Zeil."]);
		const svg = decodeURIComponent(renderKeySvg({ title: "A<B", status: "disconnected" }));
		expect(svg).toContain("A&lt;B");
		expect(svg).toContain("<line");
		expect(svg).not.toContain("Gradient");
	});
});

describe("buildAction", () => {
	const defs: ActionDef[] = [
		{ type: "slot.level.step", label: "x", params: [{ name: "slot", kind: "slot" }, { name: "delta", kind: "number", min: -1, max: 1 }] },
		{ type: "slot.mute.set", label: "y", params: [{ name: "slot", kind: "slot" }, { name: "muted", kind: "bool" }] },
		{ type: "group.select", label: "z", params: [{ name: "id", kind: "group" }] }
	];
	it("typisiert Parameter", () => {
		expect(buildAction(defs, "slot.level.step", { slot: "2", delta: "0,5" })).toEqual({ type: "slot.level.step", slot: 2, delta: 0.5 });
		expect(buildAction(defs, "slot.level.step", { slot: "1", delta: "9" })).toEqual({ type: "slot.level.step", slot: 1, delta: 1 });
		expect(buildAction(defs, "slot.mute.set", { slot: 3, muted: true })).toEqual({ type: "slot.mute.set", slot: 3, muted: true });
		expect(buildAction(defs, "group.select", { id: "g2" })).toEqual({ type: "group.select", id: "g2" });
		expect(buildAction(defs, undefined, {})).toBeNull();
	});
});
