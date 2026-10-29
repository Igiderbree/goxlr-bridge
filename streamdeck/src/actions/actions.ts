import { action } from "@elgato/streamdeck";
import { BridgeStatusBase, DialBase, GroupSelectBase, MonitoringBase, SimpleKeyAction, TargetBase, ViewToggleBase } from "./base.js";

const UUID = "com.goxlr-bridge.streamdeck";

@action({ UUID: `${UUID}.group-select` })
export class GroupSelect extends GroupSelectBase {}

@action({ UUID: `${UUID}.group-next` })
export class GroupNext extends SimpleKeyAction {
	protected readonly actionType = "group.next";
	protected readonly label = "Naechste Gruppe";
	protected readonly glyph = "next" as const;
}

@action({ UUID: `${UUID}.group-prev` })
export class GroupPrev extends SimpleKeyAction {
	protected readonly actionType = "group.prev";
	protected readonly label = "Vorherige Gruppe";
	protected readonly glyph = "prev" as const;
}

@action({ UUID: `${UUID}.view-toggle` })
export class ViewToggle extends ViewToggleBase {}

@action({ UUID: `${UUID}.monitoring` })
export class Monitoring extends MonitoringBase {}

@action({ UUID: `${UUID}.bridge-status` })
export class BridgeStatus extends BridgeStatusBase {}

@action({ UUID: `${UUID}.slot-dial` })
export class SlotDial extends DialBase {}

@action({ UUID: `${UUID}.target` })
export class TargetControl extends TargetBase {}
