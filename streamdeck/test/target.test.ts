import { describe, expect, it } from "vitest";
import { dialPressAction, dialRotateAction, keyAction, micTemplate, needsUpDown, targetDialView, targetKeyView, targetSel } from "../src/logic/target.js";

describe("Ziel steuern", () => {
	it("baut das Ziel aus den Einstellungen und verlangt die noetigen Namen", () => {
		expect(targetSel({ kind: "cell", channel: "Chat Mic", mix: "Stream Mix" })).toEqual({ kind: "cell", channel: "Chat Mic", mix: "Stream Mix" });
		expect(targetSel({ kind: "row", channel: "Chat Mic", mix: "egal" })).toEqual({ kind: "row", channel: "Chat Mic" });
		expect(targetSel({ kind: "column", mix: "Stream Mix" })).toEqual({ kind: "column", mix: "Stream Mix" });
		expect(targetSel({ kind: "cell", channel: "Chat Mic" })).toBeNull();
		expect(keyAction({ kind: "row" }, "tap")).toBeNull();
	});
	it("Werte in Prozent werden zu 0..1, Halten und langes Druecken brauchen Druecken und Loslassen", () => {
		const base = { kind: "row", channel: "Music" };
		expect(keyAction({ ...base, op: "set", value: "80" }, "tap")).toEqual({ type: "target", target: { kind: "row", channel: "Music" }, op: { op: "set", value: 0.8 } });
		expect(keyAction({ ...base, op: "step", delta: "-5" }, "tap")?.op).toEqual({ op: "step", delta: -0.05 });
		expect(keyAction({ ...base, op: "toggle2", a: 100, b: "30" }, "tap")?.op).toEqual({ op: "toggle2", a: 1, b: 0.3 });
		expect(needsUpDown({ ...base, op: "mute", mode: "hold" })).toBe(true);
		expect(needsUpDown({ ...base, op: "mute", longPress: true })).toBe(true);
		expect(needsUpDown({ ...base, op: "set" })).toBe(false);
		const down = keyAction({ ...base, mode: "toggle", longPress: true }, "down");
		expect(down).toEqual({ type: "target", target: { kind: "row", channel: "Music" }, op: { op: "mute", mode: "toggle" }, phase: "down", long_press_all: true });
	});
	it("Dial: Drehen = relativ je Rastung, Druecken = stumm umschalten", () => {
		const s = { kind: "cell", channel: "Music", mix: "Stream Mix", dialStep: "2" };
		expect(dialRotateAction(s, 3)?.op).toEqual({ op: "step", delta: 0.06 });
		expect(dialRotateAction(s, 0)).toBeNull();
		expect(dialPressAction(s)?.op).toEqual({ op: "mute", mode: "toggle" });
	});
	it("Tastenbild: rot stumm, orange teilweise, sonst Pegel; getrennt und unbekannt sichtbar", () => {
		const s = { kind: "row", channel: "Chat Mic" };
		expect(targetKeyView(true, s, { state: "muted", level: 1 })).toMatchObject({ subtitle: "stumm", color: "#DC2626", status: "active" });
		expect(targetKeyView(true, s, { state: "mixed", level: 1 })).toMatchObject({ subtitle: "teilweise", color: "#F59E0B" });
		expect(targetKeyView(true, s, { state: "unmuted", level: 1 })).toMatchObject({ subtitle: "laut", status: "inactive" });
		expect(targetKeyView(true, s, { error: "Kanal fehlt" }).subtitle).toBe("nicht gefunden");
		expect(targetKeyView(false, s, undefined).status).toBe("disconnected");
		expect(targetKeyView(true, { ...s, op: "set", value: 80 }, { state: "unmuted", level: 0.8 }).status).toBe("active");
		expect(targetDialView(true, s, { state: "unmuted", level: 0.42 })).toEqual({ title: "Chat Mic", value: "42 %", indicator: 42 });
	});
	it("Vorlage Mikrofon stumm", () => {
		expect(micTemplate("Chat Mic")).toEqual({ kind: "row", channel: "Chat Mic", op: "mute", mode: "hold", longPress: false });
		expect(micTemplate("Chat Mic", "toggle")).toEqual({ kind: "row", channel: "Chat Mic", op: "mute", mode: "toggle", longPress: true });
		expect(targetKeyView(true, { kind: "cell", channel: "Chat Mic", mix: "Stream Mix" }, { state: "muted", all: true, level: 0.5 }).subtitle).toBe("ueberall stumm");
	});
});
