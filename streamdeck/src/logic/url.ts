// Reine Logik: keine SDK-Importe.

export interface BridgeSettings {
	port?: number | string;
	token?: string;
}

export const DEFAULT_PORT = 47800;

export function normalizePort(p: unknown): number {
	const n = typeof p === "string" ? Number.parseInt(p.trim(), 10) : typeof p === "number" ? p : NaN;
	return Number.isInteger(n) && n >= 1 && n <= 65535 ? n : DEFAULT_PORT;
}

export function normalizeToken(t: unknown): string {
	return typeof t === "string" ? t.trim() : "";
}

export function httpUrl(port: unknown, path: string, token?: string): string {
	const p = path.startsWith("/") ? path : `/${path}`;
	const base = `http://127.0.0.1:${normalizePort(port)}${p}`;
	return token ? `${base}${base.includes("?") ? "&" : "?"}token=${encodeURIComponent(token)}` : base;
}

export function wsUrl(port: unknown, token: unknown): string {
	const t = normalizeToken(token);
	const base = `ws://127.0.0.1:${normalizePort(port)}/api/ws`;
	return t ? `${base}?token=${encodeURIComponent(t)}` : base;
}

export function authHeaders(token: unknown, json = false): Record<string, string> {
	const h: Record<string, string> = {};
	const t = normalizeToken(token);
	if (t) h["Authorization"] = `Bearer ${t}`;
	if (json) h["Content-Type"] = "application/json";
	return h;
}
