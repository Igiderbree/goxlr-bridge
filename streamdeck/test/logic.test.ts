import { describe, expect, it } from "vitest";
import { backoffDelay } from "../src/logic/backoff";
import { authHeaders, httpUrl, normalizePort, wsUrl } from "../src/logic/url";
import { bridgeStatusView, dialView, groupKeyView, monitoringKeyView, monitoringPress, renderBridgeSvg, renderKeySvg, viewToggleKeyView, wrapText } from "../src/logic/view";
import type { Snapshot } from "../src/logic/types";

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
describe("Ansicht-Taste", () => {
	const groups = [{ id: "g1", name: "A", alt: "g2" }, { id: "g2", name: "B", alt: null }];
	it("gedimmt ohne Alt-Gruppe", () => {
		expect(viewToggleKeyView(true, groups, "Z", { active_group: "g1" }).status).toBe("neutral");
		expect(viewToggleKeyView(true, groups, "Z", { active_group: "g2" })).toMatchObject({ status: "dimmed", subtitle: "keine Alt-Gruppe" });
		expect(viewToggleKeyView(false, groups, "Z", { active_group: "g1" }).status).toBe("disconnected");
	});
});

describe("Monitoring-Taste", () => {
	const mon = (mode: "direct" | "wavelink", resolved = true): Snapshot => ({ monitoring: { mode, resolved } });
	it("zeigt den aktiven Modus", () => {
		expect(monitoringKeyView(true, mon("direct"))).toMatchObject({ title: "Direct", status: "direct" });
		expect(monitoringKeyView(true, mon("wavelink"))).toMatchObject({ title: "Wave Link", status: "wavelink" });
	});
	it("nicht eingerichtet und getrennt", () => {
		expect(monitoringKeyView(true, mon("direct", false))).toMatchObject({ subtitle: "nicht eingerichtet", status: "dimmed" });
		expect(monitoringKeyView(true, {}).status).toBe("dimmed");
		expect(monitoringKeyView(false, mon("direct")).status).toBe("disconnected");
	});
	it("Druck-Einstellung", () => {
		expect(monitoringPress("direct")).toBe("direct");
		expect(monitoringPress("wavelink")).toBe("wavelink");
		expect(monitoringPress(undefined)).toBe("toggle");
		expect(monitoringPress("x")).toBe("toggle");
	});
});

describe("Bridge-Status-Taste", () => {
	const snap2: Snapshot = { connections: { goxlr: "connected", wavelink: "disconnected", streamdeck_clients: 2 } };
	it("Dienste, Text und Clients", () => {
		const v = bridgeStatusView(true, snap2);
		expect(v.services.map((s) => [s.name, s.state, s.text])).toEqual([["GoXLR", "connected", "verbunden"], ["Wave Link", "disconnected", "getrennt"]]);
		expect(v.clients).toBe(2);
		expect(bridgeStatusView(true, undefined).services[0].state).toBe("connecting");
	});
	it("SVG mit Farbe und Text, ohne Verlauf; getrennt klar benannt", () => {
		const svg = decodeURIComponent(renderBridgeSvg(bridgeStatusView(true, snap2)));
		expect(svg).toContain("#22c55e");
		expect(svg).toContain("#ef4444");
		expect(svg).toContain("verbunden");
		expect(svg).toContain("getrennt");
		expect(svg).toContain("Clients: 2");
		expect(svg).not.toContain("Gradient");
		expect(decodeURIComponent(renderBridgeSvg(bridgeStatusView(false)))).toMatch(/Bridge<\/text>.*getrennt<\/text>/);
	});
});

