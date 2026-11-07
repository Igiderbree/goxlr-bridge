import streamDeck from "@elgato/streamdeck";

import { BridgeStatus, GroupNext, GroupPrev, GroupSelect, Monitoring, SlotDial, TargetControl, ViewToggle } from "./actions/actions.js";
import { micTemplate } from "./logic/target.js";
import { bridge } from "./bridge.js";
import type { BridgeSettings } from "./logic/url.js";

streamDeck.actions.registerAction(new GroupSelect());
streamDeck.actions.registerAction(new GroupNext());
streamDeck.actions.registerAction(new GroupPrev());
streamDeck.actions.registerAction(new ViewToggle());
streamDeck.actions.registerAction(new Monitoring());
streamDeck.actions.registerAction(new BridgeStatus());
streamDeck.actions.registerAction(new SlotDial());
streamDeck.actions.registerAction(new TargetControl());

// Globale Einstellungen (Port, Token): bei jeder Aenderung neu verbinden.
streamDeck.settings.onDidReceiveGlobalSettings((ev) => {
	bridge.configure(ev.settings as BridgeSettings);
});

// Gruppenliste fuer den Property Inspector (der Browser darf die API wegen Origin-Pruefung nicht selbst abfragen).
streamDeck.ui.onSendToPlugin<{ event?: string }>(async (ev) => {
	const event = ev.payload?.event;
	try {
		if (event === "channels" || event === "mixes") {
			const m = await bridge.fetchMatrix();
			const names = event === "channels" ? m.channels.map((c) => c.name) : m.mixes.map((x) => x.name);
			await streamDeck.ui.sendToPropertyInspector({ event, items: names.map((n) => ({ value: n, label: n })) });
		} else if (event === "micTemplate") {
			const mic = await bridge.fetchMicChannel();
			if (!mic) throw new Error("Mikrofon-Kanal in der Bridge nicht eingerichtet (Seite Geraet)");
			await ev.action.setSettings(micTemplate(mic, (ev.payload as { mode?: string }).mode === "toggle" ? "toggle" : "hold"));
		} else if (event === "groups") {
			const groups = await bridge.fetchGroups();
			await streamDeck.ui.sendToPropertyInspector({
				event,
				items: groups.map((g) => ({ value: g.id, label: g.name }))
			});
		}
	} catch (e) {
		await streamDeck.ui.sendToPropertyInspector({
			event: event ?? "error",
			items: [{ value: "", label: `Fehler: ${e instanceof Error ? e.message : "unbekannt"} (Port/Token pruefen)`, disabled: true }]
		});
	}
});

await streamDeck.connect();
bridge.configure(await streamDeck.settings.getGlobalSettings());
