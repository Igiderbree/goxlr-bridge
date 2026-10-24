import { useState } from 'preact/hooks';
import type { FaderLed } from '../api';
import { cloneLed, defaultLed, ledOrigin, resolveLed } from '../ledlogic';
import { edit, useStore, working } from '../store';
import { FaderLedBar } from './FaderLedBar';
import { LedEditor } from './LedEditor';
import { Field } from './ui';

const ORIGIN_TEXT = { slot: 'Überschrieben', group: 'Erbt von Gruppe', display: 'Erbt vom Standard' } as const;

/** Fader-LEDs je Gruppe und Slot mit Vererbung Slot > Gruppe > Standard. */
export function LedGroupSection() {
  const s = useStore();
  const cfg = working(s);
  const [gid, setGid] = useState(cfg?.active_group ?? '');
  const [scope, setScope] = useState<'group' | number>('group');
  if (!cfg) return null;
  const gi = Math.max(0, cfg.groups.findIndex((x) => x.id === gid));
  const g = cfg.groups[gi];
  if (!g) return null;
  const display = cfg.display.fader_led ?? defaultLed();
  const slot = scope === 'group' ? null : g.slots[scope] ?? null;
  const own = scope === 'group' ? g.fader_led ?? null : slot?.fader_led ?? null;
  const effective = resolveLed(display, g, slot);
  const base = (slot?.color ?? g.color) ?? null;
  const put = (led: FaderLed | null) =>
    edit((c) => {
      const t = c.groups[gi];
      if (!t) return;
      if (scope === 'group') t.fader_led = led;
      else {
        const sl = t.slots[scope];
        if (sl) sl.fader_led = led;
      }
    });
  const name = (k: 'group' | number) => (k === 'group' ? 'Gruppe' : `Slot ${k + 1}`);
  const originText = (k: 'group' | number) => {
    if (k === 'group') return g.fader_led ? 'Überschrieben' : ORIGIN_TEXT.display;
    return ORIGIN_TEXT[ledOrigin(g, g.slots[k])];
  };

  return (
    <section class="panel">
      <h2>Fader-LEDs je Gruppe und Slot</h2>
      <p class="hint">Ein Slot erbt von seiner Gruppe, die Gruppe vom Standard. „Überschreiben“ gibt der Auswahl eigene Werte, „Erben“ entfernt sie wieder.</p>
      <Field label="Fadergruppe">
        <select value={g.id} onChange={(e) => { setGid((e.target as HTMLSelectElement).value); setScope('group'); }}>
          {cfg.groups.map((x) => <option key={x.id} value={x.id}>{x.name || x.id}</option>)}
        </select>
      </Field>
      <div class="led-scope" role="group" aria-label="Gruppe oder Slot wählen">
        {(['group', 0, 1, 2, 3] as const).map((k) => {
          const sl = k === 'group' ? null : g.slots[k];
          const bc = (sl?.color ?? g.color) ?? null;
          return (
            <button key={String(k)} type="button" class="scope-btn" aria-pressed={scope === k} onClick={() => setScope(k)}>
              <FaderLedBar led={resolveLed(display, g, sl)} base={bc} value={0.75} height={56} label={name(k)} />
              <span class="scope-text">
                <span class="scope-name">{name(k)}</span>
                <span class="sub">{originText(k)}</span>
              </span>
            </button>
          );
        })}
      </div>
      <div class="row led-origin">
        <strong>{scope === 'group' ? `Gruppe „${g.name || g.id}“` : `Slot ${scope + 1}`}</strong>
        <span class={`tag${own ? ' on' : ''}`}>{originText(scope)}</span>
        <span class="spacer" />
        {own ? (
          <button type="button" onClick={() => put(null)}>Erben</button>
        ) : (
          <button type="button" onClick={() => put(cloneLed(effective))}>Überschreiben</button>
        )}
      </div>
      <LedEditor
        key={`${g.id}-${scope}`}
        idPrefix={`g-${g.id}-${scope}`}
        led={effective}
        base={base}
        onChange={(l) => put(l)}
        testSlot={scope === 'group' ? 0 : scope}
        disabled={!own}
      />
    </section>
  );
}
