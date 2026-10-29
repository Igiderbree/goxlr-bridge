import streamDeck, { SingletonAction, type Action, type DialRotateEvent, type KeyDownEvent, type KeyUpEvent, type DialDownEvent, type WillAppearEvent, type WillDisappearEvent, type DidReceiveSettingsEvent } from "@elgato/streamdeck";
import type { JsonObject } from "@elgato/utils";

import { bridge } from "../bridge.js";
import { httpUrl } from "../logic/url.js";
import { bridgeStatusView, dialView, groupKeyView, monitoringKeyView, monitoringPress, renderBridgeSvg, renderKeySvg, simpleKeyView, slotIndex, viewToggleKeyView, type KeyView } from "../logic/view.js";
import type { BridgeAction } from "../logic/types.js";
import { dialPressAction, dialRotateAction, keyAction, needsUpDown, statusKey, targetDialView, targetKeyView, targetSel, type TargetSettings, type TargetStatus } from "../logic/target.js";

/** Alle sichtbaren Instanzen aller Aktionen; wird bei Zustandsaenderung neu gezeichnet. */
const registry = new Set<BridgeActionBase<JsonObject>>();
bridge.onChange(() => {
	for (const a of registry) void a.refreshAll();
});

abstract class BridgeActionBase<S extends JsonObject> extends SingletonAction<S> {
	protected settings = new Map<string, S>();

	constructor() {
		super();
		registry.add(this as unknown as BridgeActionBase<JsonObject>);
	}

	protected abstract draw(action: Action<S>, settings: S): Promise<void>;
	protected abstract trigger(settings: S): BridgeAction | null | Promise<BridgeAction | null>;

	async refreshAll(): Promise<void> {
		for (const a of this.actions) {
			const s = this.settings.get(a.id);
			if (s) await this.draw(a, s).catch(() => undefined);
		}
	}

	override async onWillAppear(ev: WillAppearEvent<S>): Promise<void> {
		this.settings.set(ev.action.id, ev.payload.settings);
		await this.draw(ev.action, ev.payload.settings);
	}

	override onWillDisappear(ev: WillDisappearEvent<S>): void {
		this.settings.delete(ev.action.id);
	}

	override async onDidReceiveSettings(ev: DidReceiveSettingsEvent<S>): Promise<void> {
		this.settings.set(ev.action.id, ev.payload.settings);
		await this.draw(ev.action, ev.payload.settings);
	}

	protected async fire(action: Action<S>, settings: S): Promise<void> {
		const a = await this.trigger(settings);
		const ok = a ? await bridge.send(a) : false;
		if (!ok && (action.isKey() || action.isDial())) await action.showAlert();
	}

	override async onKeyDown(ev: KeyDownEvent<S>): Promise<void> {
		await this.fire(ev.action, ev.payload.settings);
	}
}

abstract class KeyActionBase<S extends JsonObject> extends BridgeActionBase<S> {
	protected abstract view(settings: S): KeyView;

	protected async draw(action: Action<S>, settings: S): Promise<void> {
		if (!action.isKey()) return;
		await action.setTitle("");
		await action.setImage(renderKeySvg(this.view(settings)));
	}
}

export abstract class SimpleKeyAction extends KeyActionBase<JsonObject> {
	protected abstract readonly actionType: string;
	protected abstract readonly label: string;
	protected abstract readonly glyph: KeyView["glyph"];

	protected view(): KeyView {
		return simpleKeyView(bridge.connected, this.label, this.glyph);
	}

	protected trigger(): BridgeAction {
		return { type: this.actionType };
	}
}

export type GroupSettings = { groupId?: string };

export abstract class GroupSelectBase extends KeyActionBase<GroupSettings> {
	protected view(s: GroupSettings): KeyView {
		return groupKeyView(bridge.connected, bridge.groups, s.groupId, bridge.snapshot);
	}
	protected trigger(s: GroupSettings): BridgeAction | null {
		return s.groupId ? { type: "group.select", id: s.groupId } : null;
	}
}

export class ViewToggleBase extends KeyActionBase<JsonObject> {
	protected view(): KeyView {
		return viewToggleKeyView(bridge.connected, bridge.groups, "Zeile / Spalte", bridge.snapshot);
	}
	protected trigger(): BridgeAction {
		return { type: "view.toggle" };
	}
}

export type MonitoringSettings = { press?: string };

export abstract class MonitoringBase extends KeyActionBase<MonitoringSettings> {
	protected view(): KeyView {
		return monitoringKeyView(bridge.connected, bridge.snapshot);
	}
	protected trigger(s: MonitoringSettings): BridgeAction {
		return { type: "monitoring.mode", mode: monitoringPress(s.press) };
	}
}

export abstract class BridgeStatusBase extends BridgeActionBase<JsonObject> {
	protected async draw(action: Action<JsonObject>): Promise<void> {
		if (!action.isKey()) return;
		await action.setTitle("");
		await action.setImage(renderBridgeSvg(bridgeStatusView(bridge.connected, bridge.snapshot)));
	}
	protected trigger(): null {
		return null;
	}
	override async onKeyDown(ev: KeyDownEvent<JsonObject>): Promise<void> {
		try {
			await streamDeck.system.openUrl(httpUrl(bridge.currentPort, "/"));
		} catch {
			await ev.action.showAlert();
		}
	}
}
export type DialSettings = { slot?: string | number; step?: string | number };

export abstract class DialBase extends BridgeActionBase<DialSettings> {
	protected async draw(action: Action<DialSettings>, s: DialSettings): Promise<void> {
		if (!action.isDial()) return;
		const v = dialView(bridge.connected, s.slot, bridge.snapshot);
		await action.setFeedback({ title: v.title, value: v.value, indicator: { value: v.indicator } });
	}
	protected trigger(s: DialSettings): BridgeAction {
		return { type: "slot.mute.toggle", slot: slotIndex(s.slot) };
	}
	override async onKeyDown(): Promise<void> {
		/* Dial hat keine Tasten */
	}
	override async onDialDown(ev: DialDownEvent<DialSettings>): Promise<void> {
		await this.fire(ev.action, ev.payload.settings);
	}
	override async onDialRotate(ev: DialRotateEvent<DialSettings>): Promise<void> {
		const s = ev.payload.settings;
		const pct = Number.parseFloat(String(s.step ?? "2").replace(",", "."));
		const step = Number.isFinite(pct) && pct > 0 ? Math.min(pct, 50) : 2;
		const delta = Math.max(-1, Math.min(1, (ev.payload.ticks * step) / 100));
		const ok = await bridge.send({ type: "slot.level.step", slot: slotIndex(s.slot), delta });
		if (!ok) await ev.action.showAlert();
	}
}

/**
 * "Ziel steuern": Taste und Stream-Deck-+-Dial auf ein Wave-Link-Ziel (Zelle, Zeile, Spalte).
 * Der Zustand kommt von der Bridge (POST /api/target/state), höchstens alle 250 ms.
 */
export abstract class TargetBase extends BridgeActionBase<TargetSettings> {
	private states = new Map<string, TargetStatus>();
	private polling: ReturnType<typeof setTimeout> | null = null;
	private lastPoll = 0;

	override async refreshAll(): Promise<void> {
		this.schedulePoll();
		await super.refreshAll();
	}

	private schedulePoll(): void {
		if (this.polling) return;
		const wait = Math.max(0, 250 - (Date.now() - this.lastPoll));
		this.polling = setTimeout(() => {
			this.polling = null;
			this.lastPoll = Date.now();
			void this.poll();
		}, wait);
	}

	private async poll(): Promise<void> {
		if (!bridge.connected) return;
		const keys = new Map<string, unknown>();
		for (const s of this.settings.values()) {
			const sel = targetSel(s);
			if (sel) keys.set(statusKey(s), sel);
		}
		try {
			const list = [...keys.entries()];
			const states = await bridge.targetStates(list.map(([, sel]) => sel));
			list.forEach(([k], i) => this.states.set(k, states[i] ?? { error: "keine Antwort" }));
		} catch {
			return; // Bridge gerade nicht erreichbar: altes Bild bleibt
		}
		for (const a of this.actions) {
			const s = this.settings.get(a.id);
			if (s) await this.draw(a, s).catch(() => undefined);
		}
	}

	protected async draw(action: Action<TargetSettings>, s: TargetSettings): Promise<void> {
		const st = this.states.get(statusKey(s));
		if (action.isDial()) {
			const v = targetDialView(bridge.connected, s, st);
			await action.setFeedback({ title: v.title, value: v.value, indicator: { value: v.indicator } });
			return;
		}
		if (!action.isKey()) return;
		await action.setTitle("");
		await action.setImage(renderKeySvg(targetKeyView(bridge.connected, s, st)));
	}

	protected trigger(s: TargetSettings): BridgeAction | null {
		return keyAction(s, "tap");
	}

	override async onWillAppear(ev: WillAppearEvent<TargetSettings>): Promise<void> {
		await super.onWillAppear(ev);
		this.schedulePoll();
	}

	override async onDidReceiveSettings(ev: DidReceiveSettingsEvent<TargetSettings>): Promise<void> {
		await super.onDidReceiveSettings(ev);
		this.schedulePoll();
	}

	private async sendOrAlert(action: Action<TargetSettings>, a: BridgeAction | null): Promise<void> {
		const ok = a ? await bridge.send(a) : false;
		if (!ok && (action.isKey() || action.isDial())) await action.showAlert();
		this.schedulePoll();
	}

	override async onKeyDown(ev: KeyDownEvent<TargetSettings>): Promise<void> {
		const s = ev.payload.settings;
		await this.sendOrAlert(ev.action, keyAction(s, needsUpDown(s) ? "down" : "tap"));
	}

	override async onKeyUp(ev: KeyUpEvent<TargetSettings>): Promise<void> {
		const s = ev.payload.settings;
		if (needsUpDown(s)) await this.sendOrAlert(ev.action, keyAction(s, "up"));
	}

	override async onDialDown(ev: DialDownEvent<TargetSettings>): Promise<void> {
		await this.sendOrAlert(ev.action, dialPressAction(ev.payload.settings));
	}

	override async onDialRotate(ev: DialRotateEvent<TargetSettings>): Promise<void> {
		await this.sendOrAlert(ev.action, dialRotateAction(ev.payload.settings, ev.payload.ticks));
	}
}
