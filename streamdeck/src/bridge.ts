import { backoffDelay } from "./logic/backoff.js";
import type { BridgeAction, GroupInfo, Snapshot } from "./logic/types.js";
import { authHeaders, httpUrl, normalizePort, normalizeToken, wsUrl, type BridgeSettings } from "./logic/url.js";

type Listener = () => void;

interface Pending {
	resolve: (ok: boolean) => void;
	timer: ReturnType<typeof setTimeout>;
}

/** Verbindung zur goxlr-bridge: WebSocket mit Backoff-Reconnect, REST-Helfer. */
export class Bridge {
	private ws: WebSocket | null = null;
	private port = normalizePort(undefined);
	private token = "";
	private attempt = 0;
	private retry: ReturnType<typeof setTimeout> | null = null;
	private generation = 0;
	private listeners = new Set<Listener>();
	private pending = new Map<string, Pending>();
	private seq = 0;

	connected = false;
	snapshot: Snapshot | undefined;
	groups: GroupInfo[] = [];

	get currentPort(): number {
		return this.port;
	}

	onChange(fn: Listener): void {
		this.listeners.add(fn);
	}

	private emit(): void {
		for (const l of this.listeners) l();
	}

	/** Setzt Port/Token; verbindet neu, wenn sich etwas geaendert hat. */
	configure(s: BridgeSettings | undefined): void {
		const port = normalizePort(s?.port);
		const token = normalizeToken(s?.token);
		const changed = port !== this.port || token !== this.token || (!this.ws && !this.retry);
		this.port = port;
		this.token = token;
		if (changed) this.restart();
	}

	private restart(): void {
		this.generation++;
		if (this.retry) clearTimeout(this.retry);
		this.retry = null;
		this.attempt = 0;
		this.dropSocket();
		this.open();
	}

	private dropSocket(): void {
		const ws = this.ws;
		this.ws = null;
		if (ws) {
			ws.onopen = ws.onmessage = ws.onerror = ws.onclose = null;
			try {
				ws.close();
			} catch {
				/* ignorieren */
			}
		}
		if (this.connected) {
			this.connected = false;
			this.emit();
		}
	}

	private open(): void {
		const gen = this.generation;
		let ws: WebSocket;
		try {
			ws = new WebSocket(wsUrl(this.port, this.token));
		} catch {
			this.scheduleRetry(gen);
			return;
		}
		this.ws = ws;
		ws.onopen = () => {
			if (gen !== this.generation) return;
			this.attempt = 0;
			this.connected = true;
			ws.send(JSON.stringify({ type: "hello", client: "streamdeck" }));
			void this.refreshGroups();
			this.emit();
		};
		ws.onmessage = (ev) => {
			if (gen !== this.generation) return;
			this.handleMessage(String(ev.data));
		};
		ws.onerror = () => {
			/* close folgt */
		};
		ws.onclose = () => {
			if (gen !== this.generation) return;
			this.ws = null;
			if (this.connected) {
				this.connected = false;
				this.emit();
			}
			this.scheduleRetry(gen);
		};
	}

	private scheduleRetry(gen: number): void {
		if (gen !== this.generation || this.retry) return;
		const delay = backoffDelay(this.attempt++);
		this.retry = setTimeout(() => {
			this.retry = null;
			if (gen === this.generation) this.open();
		}, delay);
	}

	private handleMessage(raw: string): void {
		let msg: { type?: string; data?: Snapshot; id?: string; ok?: boolean };
		try {
			msg = JSON.parse(raw);
		} catch {
			return;
		}
		if (msg.type === "state" && msg.data) {
			this.snapshot = msg.data;
			this.emit();
		} else if (msg.type === "config_changed") {
			void this.refreshGroups();
		} else if (msg.type === "action_result" && msg.id) {
			const p = this.pending.get(msg.id);
			if (p) {
				clearTimeout(p.timer);
				this.pending.delete(msg.id);
				p.resolve(!!msg.ok);
			}
		}
	}

	private async getJson<T>(path: string): Promise<T> {
		const res = await fetch(httpUrl(this.port, path), { headers: authHeaders(this.token), signal: AbortSignal.timeout(4000) });
		if (!res.ok) throw new Error(`HTTP ${res.status}`);
		return (await res.json()) as T;
	}

	async refreshGroups(): Promise<GroupInfo[]> {
		try {
			this.groups = await this.getJson<GroupInfo[]>("/api/groups");
			this.emit();
		} catch {
			/* alte Liste behalten */
		}
		return this.groups;
	}

	fetchGroups(): Promise<GroupInfo[]> {
		return this.getJson<GroupInfo[]>("/api/groups");
	}

	/** Kanal- und Mixnamen aus Wave Link (für den Property Inspector). */
	fetchMatrix(): Promise<{ channels: { name: string }[]; mixes: { name: string }[] }> {
		return this.getJson("/api/matrix");
	}

	/** Name des Mikrofon-Kanals in Wave Link (Monitoring-Einstellung der Bridge). */
	async fetchMicChannel(): Promise<string> {
		const c = await this.getJson<{ monitoring?: { mic_channel?: string } }>("/api/config");
		return c.monitoring?.mic_channel ?? "";
	}

	/** Zustände von Zielen (stumm/laut/teilweise, Pegel), wie die Bridge sie sieht. */
	async targetStates(targets: unknown[]): Promise<{ state?: "muted" | "unmuted" | "mixed"; level?: number | null; error?: string }[]> {
		if (targets.length === 0) return [];
		const res = await fetch(httpUrl(this.port, "/api/target/state"), {
			method: "POST",
			headers: authHeaders(this.token, true),
			body: JSON.stringify({ targets }),
			signal: AbortSignal.timeout(3000)
		});
		if (!res.ok) throw new Error(`HTTP ${res.status}`);
		return ((await res.json()) as { states: [] }).states;
	}

	/** Sendet eine Action (WebSocket, sonst REST). Liefert true bei Erfolg. */
	async send(action: BridgeAction): Promise<boolean> {
		if (this.ws && this.connected && this.ws.readyState === 1) {
			const id = `sd-${++this.seq}`;
			return new Promise<boolean>((resolve) => {
				const timer = setTimeout(() => {
					this.pending.delete(id);
					resolve(false);
				}, 3000);
				this.pending.set(id, { resolve, timer });
				this.ws!.send(JSON.stringify({ type: "action", id, action, source: "streamdeck" }));
			});
		}
		try {
			const res = await fetch(httpUrl(this.port, "/api/actions"), {
				method: "POST",
				headers: authHeaders(this.token, true),
				body: JSON.stringify({ ...action, source: "streamdeck" }),
				signal: AbortSignal.timeout(4000)
			});
			return res.ok;
		} catch {
			return false;
		}
	}
}

export const bridge = new Bridge();
