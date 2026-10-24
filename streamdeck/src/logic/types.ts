// Typen der goxlr-bridge-API (API.md, api_version 1), nur was das Plugin braucht.

export type ConnState = "connected" | "connecting" | "disconnected";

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

export interface Snapshot {
	connections?: { goxlr?: ConnState; wavelink?: ConnState; streamdeck_clients?: number };
	active_group?: string | null;
	slots?: SlotState[];
}

export interface GroupInfo {
	id: string;
	name: string;
	kind?: string;
	color?: string | null;
}

export interface ActionParamDef {
	name: string;
	kind: "slot" | "group" | "bool" | "number";
	min?: number;
	max?: number;
}

export interface ActionDef {
	type: string;
	label: string;
	params?: ActionParamDef[];
}

export type BridgeAction = { type: string } & Record<string, unknown>;
