// Reconnect-Backoff: exponentiell, gedeckelt, optionaler Jitter (0..1 injizierbar).

export interface BackoffOptions {
	baseMs?: number;
	maxMs?: number;
	factor?: number;
	jitter?: number; // Anteil, z. B. 0.2 = bis zu 20 % zusaetzlich
}

export function backoffDelay(attempt: number, opts: BackoffOptions = {}, random: () => number = Math.random): number {
	const { baseMs = 500, maxMs = 15000, factor = 2, jitter = 0.2 } = opts;
	const a = Math.max(0, Math.floor(attempt));
	const raw = Math.min(maxMs, baseMs * Math.pow(factor, a));
	return Math.round(raw + raw * jitter * random());
}
