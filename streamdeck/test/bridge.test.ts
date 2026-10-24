import { spawn, type ChildProcess } from "node:child_process";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { Bridge } from "../src/bridge";

const PORT = 47811;
let proc: ChildProcess;
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function until(fn: () => boolean, ms = 5000) {
	const t = Date.now();
	while (!fn() && Date.now() - t < ms) await wait(30);
	if (!fn()) throw new Error("Timeout");
}

beforeAll(async () => {
	proc = spawn(process.execPath, ["mock/server.mjs"], { env: { ...process.env, MOCK_PORT: String(PORT), MOCK_TOKEN: "tok" }, stdio: "pipe" });
	await new Promise<void>((res) => proc.stdout!.once("data", () => res()));
});
afterAll(() => proc.kill());

describe("Bridge gegen Mock-Server", () => {
	it("falsches Token verbindet nicht, richtiges schon; Action wechselt Gruppe", async () => {
		const b = new Bridge();
		b.configure({ port: PORT, token: "falsch" });
		await wait(500);
		expect(b.connected).toBe(false);
		b.configure({ port: PORT, token: "tok" });
		await until(() => b.connected && !!b.snapshot);
		expect(b.snapshot?.active_group).toBe("g1");
		expect(b.snapshot?.connections?.streamdeck_clients).toBe(1);
		expect((await b.fetchGroups()).map((g) => g.id)).toEqual(["g1", "g2", "g3"]);
		const defs = (await (await fetch(`http://127.0.0.1:${PORT}/api/actions`, { headers: { Authorization: "Bearer tok" } })).json()) as { type: string; params: { kind: string; options?: string[] }[] }[];
		expect(defs.find((d) => d.type === "monitoring.mode")?.params[0]).toMatchObject({ kind: "choice", options: ["direct", "wavelink", "toggle"] });
		expect((await b.fetchGroups())[0].alt).toBe("g2");
		expect(await b.send({ type: "group.select", id: "g3" })).toBe(true);
		await until(() => b.snapshot?.active_group === "g3");
		expect(await b.send({ type: "slot.mute.toggle", slot: 0 })).toBe(true);
		await until(() => b.snapshot?.slots?.[0].muted === true);
		expect(await b.send({ type: "group.select", id: "nope" })).toBe(false);
		expect(b.snapshot?.monitoring).toMatchObject({ mode: "wavelink", resolved: true });
		expect(await b.send({ type: "monitoring.mode", mode: "toggle" })).toBe(true);
		await until(() => b.snapshot?.monitoring?.mode === "direct");
		expect(await b.send({ type: "monitoring.mode", mode: "wavelink" })).toBe(true);
		await until(() => b.snapshot?.monitoring?.mode === "wavelink");
		expect(await b.send({ type: "monitoring.mode", mode: "direct" })).toBe(true);
		await until(() => b.snapshot?.monitoring?.mode === "direct");
		expect(await b.send({ type: "monitoring.mode", mode: "quatsch" })).toBe(false);
		b.configure({ port: PORT, token: "x" });
	});
});

