import streamDeck from "@elgato/streamdeck";

import { BridgeStatus, GroupNext, GroupPrev, GroupSelect, Monitoring, SlotDial, ViewToggle } from "./actions/actions.js";
import { bridge } from "./bridge.js";
import type { BridgeSettings } from "./logic/url.js";

streamDeck.actions.registerAction(new GroupSelect());
streamDeck.actions.registerAction(new GroupNext());
streamDeck.actions.registerAction(new GroupPrev());
streamDeck.actions.registerAction(new ViewToggle());
streamDeck.actions.registerAction(new Monitoring());
streamDeck.actions.registerAction(new BridgeStatus());
streamDeck.actions.registerAction(new SlotDial());

// Globale Einstellungen (Port, Token): bei jeder Aenderung neu verbinden.
streamDeck.settings.onDidReceiveGlobalSettings((ev) => {
	bridge.configure(ev.settings as BridgeSettings);
});

// Gruppenliste fuer den Property Inspector (der Browser darf die API wegen Origin-Pruefung nicht selbst abfragen).
streamDeck.ui.onSendToPlugin<{ event?: string }>(async (ev) => {
	const event = ev.payload?.event;
	try {
		if (event === "groups") {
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
