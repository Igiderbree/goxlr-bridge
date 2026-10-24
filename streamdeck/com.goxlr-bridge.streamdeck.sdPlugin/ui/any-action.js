// Dynamische Parameter fuer "Beliebige Action": Registry kommt ueber das Plugin (GET /api/actions).
(() => {
	const client = SDPIComponents.streamDeckClient;
	const box = document.getElementById("params");
	let defs = [];
	let current = "";

	const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/"/g, "&quot;");

	function field(p) {
		const s = `params.${p.name}`;
		switch (p.kind) {
			case "slot":
				return `<sdpi-item label="Slot"><sdpi-select setting="${s}" default="0"><option value="0">Slot 1</option><option value="1">Slot 2</option><option value="2">Slot 3</option><option value="3">Slot 4</option></sdpi-select></sdpi-item>`;
			case "group":
				return `<sdpi-item label="Gruppe"><sdpi-select setting="${s}" datasource="groups" loading="Lade Gruppen..." placeholder="Gruppe waehlen"></sdpi-select></sdpi-item>`;
			case "bool":
				return `<sdpi-item label="${esc(p.name)}"><sdpi-checkbox setting="${s}" label="ein"></sdpi-checkbox></sdpi-item>`;
			default: {
				const range = p.min !== undefined && p.max !== undefined ? ` (${p.min} bis ${p.max})` : "";
				return `<sdpi-item label="${esc(p.name)}${range}"><sdpi-textfield setting="${s}" placeholder="${p.min ?? 0}"></sdpi-textfield></sdpi-item>`;
			}
		}
	}

	function render(type) {
		if (type === current) return;
		current = type;
		const def = defs.find((d) => d.type === type);
		box.innerHTML = (def?.params ?? []).map(field).join("");
	}

	client.sendToPropertyInspector.subscribe((ev) => {
		if (ev.payload && ev.payload.event === "actionDefs") {
			defs = ev.payload.defs || [];
			current = "";
			client.getSettings().then((s) => render(s.settings?.actionType));
		}
	});
	client.didReceiveSettings.subscribe((ev) => render(ev.payload?.settings?.actionType));
	document.querySelector('sdpi-select[setting="actionType"]').addEventListener("change", (e) => {
		render(e.target.value);
	});
	client.send("sendToPlugin", { event: "actionDefs" });
	document.getElementById("reload").addEventListener("click", () => {
		setTimeout(() => client.send("sendToPlugin", { event: "actionDefs" }), 900);
	});
})();
