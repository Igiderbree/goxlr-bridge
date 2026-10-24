// Typen der goxlr-bridge-API (API.md, api_version 1), nur was das Plugin braucht.

export type ConnState = "connected" | "connecting" | "disconnected";

export type MonitoringMode = "direct" | "wavelink";

export interface SlotState {
	index: number;
	name: string | null;
	color: string | null;
	target: unknown;
	level: number | null;
	fader?: number;
	muted: boolean;
	touched?: boolean;
}

export interface MonitoringState {
	mode?: MonitoringMode;
	resolved?: boolean;
	cell_present?: boolean;
	user_mute?: boolean;
}

export interface Snapshot {
	connections?: { goxlr?: ConnState; wavelink?: ConnState; streamdeck_clients?: number };
	monitoring?: MonitoringState;
	active_group?: string | null;
	slots?: SlotState[];
}

export interface GroupInfo {
	id: string;
	name: string;
	kind?: string;
	color?: string | null;
	alt?: string | null;
}

export type BridgeAction = { type: string } & Record<string, unknown>;
