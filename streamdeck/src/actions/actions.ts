import { action } from "@elgato/streamdeck";
import { GroupSelectBase, SimpleKeyAction, SlotMuteBase, AnyActionBase, DialBase } from "./base.js";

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
export class ViewToggle extends SimpleKeyAction {
	protected readonly actionType = "view.toggle";
	protected readonly label = "Zeile / Spalte";
	protected readonly glyph = "toggle" as const;
}

@action({ UUID: `${UUID}.slot-mute` })
export class SlotMute extends SlotMuteBase {}

@action({ UUID: `${UUID}.any-action` })
export class AnyAction extends AnyActionBase {}

@action({ UUID: `${UUID}.slot-dial` })
export class SlotDial extends DialBase {}
