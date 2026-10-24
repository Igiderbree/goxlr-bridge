import { useState } from 'preact/hooks';
import type { Group, GroupKind, Matrix, Slot } from '../api';
import { ColorField, ErrorList, Field, Loading, Lock, PageHeader } from '../components/ui';
import { confirmDialog } from '../components/Dialog';
import { CurveEditor } from '../components/CurveEditor';
import { moveItem, newGroup, nextGroupId, round, slotLevel, validateGroup } from '../logic';
import { edit, useStore, working, writable } from '../store';

const KIND_LABEL: Record<GroupKind, string> = { mix: 'Mix (Spalte)', channel: 'Kanal (Zeile)', free: 'Frei' };
const EMPTY: Matrix = { channels: [], mixes: [] };

function TargetSelect(props: { label: string; value: string | null; options: { id: string; name: string }[]; onChange: (v: string | null) => void; empty: string }) {
  const known = props.value === null || props.options.some((o) => o.id === props.value);
  return (
    <Field label={props.label}>
      <select value={props.value ?? ''} onChange={(e) => props.onChange((e.target as HTMLSelectElement).value || null)}>
        <option value="">{props.empty}</option>
        {!known && <option value={props.value ?? ''}>Unbekannt: {props.value}</option>}
        {props.options.map((o) => <option key={o.id} value={o.id}>{o.name}</option>)}
      </select>
    </Field>
  );
}

export function GroupsView() {
  const s = useStore();
  const cfg = working(s);
  const canWrite = writable(s);
  const matrix = s.snapshot?.matrix ?? EMPTY;
  const [selId, setSelId] = useState<string | null>(null);
  const [slotIdx, setSlotIdx] = useState(0);
  const [pos, setPos] = useState(0.5);

  if (!cfg) return (<><PageHeader title="Fadergruppen" /><Loading /></>);
  const groups = cfg.groups;
  const idx = Math.max(0, groups.findIndex((g) => g.id === selId));
  const group = groups[idx];

  const upd = (fn: (g: Group) => void) => edit((c) => { const g = c.groups.find((x) => x.id === group?.id); if (g) fn(g); });
  const updSlot = (i: number, fn: (sl: Slot) => void) => upd((g) => { const sl = g.slots[i]; if (sl) fn(sl); });

  function add() {
    const id = nextGroupId(groups);
    edit((c) => void c.groups.push(newGroup(id)));
    setSelId(id);
  }
  function duplicate() {
    if (!group) return;
    const id = nextGroupId(groups);
    edit((c) => {
      const copy = structuredClone(group);
      copy.id = id;
      copy.name = `${group.name} (Kopie)`;
      c.groups.splice(idx + 1, 0, copy);
    });
    setSelId(id);
  }
  async function remove() {
    if (!group) return;
    if (groups.length <= 1) return;
    const refs = Object.entries(cfg!.buttons).filter(([, a]) => a.type === 'group.select' && a.id === group.id).length
      + Object.values(cfg!.encoders).flatMap((e) => [e.cw, e.ccw]).filter((a) => a.type === 'group.select' && a.id === group.id).length;
    const ok = await confirmDialog({
      title: `Gruppe „${group.name}“ löschen?`,
      body: refs ? [`${refs} Tasten-/Encoder-Aktionen verweisen auf diese Gruppe und werden auf „Keine Aktion“ gesetzt.`, 'Die Änderung wird erst mit „Speichern“ wirksam.'] : 'Die Änderung wird erst mit „Speichern“ wirksam.',
      confirmLabel: 'Löschen',
      danger: true,
    });
    if (!ok) return;
    edit((c) => {
      c.groups = c.groups.filter((g) => g.id !== group.id);
      c.groups.forEach((g) => { if (g.alt === group.id) g.alt = null; });
      if (c.active_group === group.id) c.active_group = c.groups[0]!.id;
      const reset = (a: { type: string; [k: string]: unknown }) => (a.type === 'group.select' && a.id === group.id ? { type: 'noop' } : a);
      for (const k of Object.keys(c.buttons)) c.buttons[k] = reset(c.buttons[k]!);
      for (const e of Object.values(c.encoders)) { e.cw = reset(e.cw); e.ccw = reset(e.ccw); }
    });
    setSelId(null);
  }
  function move(d: number) {
    edit((c) => { c.groups = moveItem(c.groups, idx, d); });
  }

  const slot = group?.slots[slotIdx];
  const chName = (id: string | null) => matrix.channels.find((c) => c.id === id)?.name ?? null;
  const mxName = (id: string | null) => matrix.mixes.find((m) => m.id === id)?.name ?? null;
  const slotAutoName = (g: Group, sl: Slot) => {
    if (g.kind === 'mix') return chName(sl.channel);
    if (g.kind === 'channel') return mxName(sl.mix);
    return chName(sl.channel) ?? mxName(sl.mix);
  };
  const errs = group ? validateGroup(group, groups) : [];

  return (
    <>
      <PageHeader title="Fadergruppen">
        <div class="row">
          {canWrite && <button type="button" onClick={add}>Neue Gruppe</button>}
        </div>
      </PageHeader>
      {s.snapshot === null && <p class="hint">Wave-Link-Matrix noch nicht geladen: Ziel-Auswahl ist leer, bis die Bridge verbunden ist.</p>}
      <div class="split">
        <ul class="list" aria-label="Gruppen">
          {groups.map((g) => (
            <li key={g.id}>
              <button type="button" class="list-item" aria-current={g.id === group?.id} onClick={() => { setSelId(g.id); setSlotIdx(0); }}>
                <span class="swatch" style={{ '--swatch': g.color ?? undefined } as never} aria-hidden="true" />
                <span style={{ marginLeft: '8px' }}>
                  {g.name || '(ohne Name)'}
                  <span class="sub"> {KIND_LABEL[g.kind]}{g.id === cfg.active_group ? ', aktiv' : ''}</span>
                </span>
              </button>
            </li>
          ))}
        </ul>
        {group && (
          <div>
            <Lock locked={!canWrite}>
            <section class="panel">
              <div class="row" style={{ marginBottom: '8px' }}>
                <h2 style={{ margin: 0 }} class="spacer">Gruppe</h2>
                <button type="button" class="small" onClick={() => move(-1)} disabled={idx === 0}>Hoch</button>
                <button type="button" class="small" onClick={() => move(1)} disabled={idx === groups.length - 1}>Runter</button>
                <button type="button" class="small" onClick={duplicate}>Duplizieren</button>
                <button type="button" class="small" onClick={() => void remove()} disabled={groups.length <= 1}>Löschen</button>
              </div>
              <div class="form-grid">
                <Field label="Name"><input type="text" value={group.name} onInput={(e) => upd((g) => { g.name = (e.target as HTMLInputElement).value; })} /></Field>
                <Field label="Typ">
                  <select value={group.kind} onChange={(e) => upd((g) => {
                    g.kind = (e.target as HTMLSelectElement).value as GroupKind;
                    if (g.kind !== 'mix') g.mix = null;
                    if (g.kind !== 'channel') g.channel = null;
                    g.slots.forEach((sl) => {
                      if (g.kind === 'mix') sl.mix = null;
                      if (g.kind === 'channel') sl.channel = null;
                    });
                  })}>
                    {(Object.keys(KIND_LABEL) as GroupKind[]).map((k) => <option key={k} value={k}>{KIND_LABEL[k]}</option>)}
                  </select>
                </Field>
                {group.kind === 'mix' && (
                  <TargetSelect label="Mix" value={group.mix} options={matrix.mixes} empty="Bitte wählen" onChange={(v) => upd((g) => { g.mix = v; })} />
                )}
                {group.kind === 'channel' && (
                  <TargetSelect label="Kanal" value={group.channel} options={matrix.channels} empty="Bitte wählen" onChange={(v) => upd((g) => { g.channel = v; })} />
                )}
                <Field label="Alt-Gruppe (für „Ansicht wechseln“)">
                  <select value={group.alt ?? ''} onChange={(e) => upd((g) => { g.alt = (e.target as HTMLSelectElement).value || null; })}>
                    <option value="">Keine</option>
                    {groups.filter((g) => g.id !== group.id).map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
                  </select>
                </Field>
                <ColorField label="Gruppenfarbe" value={group.color} onChange={(v) => upd((g) => { g.color = v; })} />
              </div>
              <p class="hint">
                {group.kind === 'mix' && 'Slot i zeigt den gewählten Kanal in diesem Mix.'}
                {group.kind === 'channel' && 'Slot i zeigt diesen Kanal im gewählten Mix.'}
                {group.kind === 'free' && 'Jeder Slot hat Kanal und Mix; nur Kanal = Kanal-Master, nur Mix = Mix-Master.'}
              </p>
            </section>
            </Lock>

            <section class="panel">
              <div class="row" style={{ marginBottom: '8px' }}>
                <h2 style={{ margin: 0 }} class="spacer">Vorschau</h2>
                <label class="row">
                  <span class="field-label">Fader-Position {Math.round(pos * 100)} %</span>
                  <input type="range" min="0" max="1" step="0.01" value={pos} style={{ width: '160px' }} onInput={(e) => setPos(Number((e.target as HTMLInputElement).value))} />
                </label>
              </div>
              <div class="preview">
                {group.slots.map((sl, i) => {
                  const name = sl.name?.trim() || slotAutoName(group, sl) || `Slot ${i + 1}`;
                  const empty = !sl.channel && !sl.mix && group.kind === 'free' || (group.kind === 'mix' && !sl.channel) || (group.kind === 'channel' && !sl.mix);
                  return (
                    <button key={i} type="button" class="preview-slot" aria-pressed={i === slotIdx} onClick={() => setSlotIdx(i)} style={{ '--swatch': (sl.color ?? group.color) ?? undefined } as never}>
                      <span class="name">{name}</span>
                      <span class="sub">{empty ? 'leer' : `${round(slotLevel(sl, pos) * 100, 0)} %`}</span>
                      <span class="meter" aria-hidden="true"><span class="meter-fill" style={{ display: 'block', width: `${empty ? 0 : slotLevel(sl, pos) * 100}%`, background: (sl.color ?? group.color) ?? undefined }} /></span>
                    </button>
                  );
                })}
              </div>
            </section>

            {slot && (
              <Lock locked={!canWrite}>
              <section class="panel">
                <h2>Slot {slotIdx + 1}</h2>
                <div class="form-grid">
                  {(group.kind === 'mix' || group.kind === 'free') && (
                    <TargetSelect label="Kanal" value={slot.channel} options={matrix.channels} empty={group.kind === 'free' ? 'Kein Kanal' : 'Leer'} onChange={(v) => updSlot(slotIdx, (x) => { x.channel = v; })} />
                  )}
                  {(group.kind === 'channel' || group.kind === 'free') && (
                    <TargetSelect label="Mix" value={slot.mix} options={matrix.mixes} empty={group.kind === 'free' ? 'Kein Mix' : 'Leer'} onChange={(v) => updSlot(slotIdx, (x) => { x.mix = v; })} />
                  )}
                  <Field label="Anzeigename" hint={`Leer = Name aus Wave Link${slotAutoName(group, slot) ? ` (${slotAutoName(group, slot)})` : ''}`}>
                    <input type="text" value={slot.name ?? ''} onInput={(e) => updSlot(slotIdx, (x) => { x.name = (e.target as HTMLInputElement).value || null; })} />
                  </Field>
                  <ColorField label="Farbe" value={slot.color} fallback={group.color} onChange={(v) => updSlot(slotIdx, (x) => { x.color = v; })} />
                  <Field label="Min (0..1)"><input type="number" step="0.05" min="0" max="1" value={slot.min} onInput={(e) => updSlot(slotIdx, (x) => { x.min = Number((e.target as HTMLInputElement).value); })} /></Field>
                  <Field label="Max (0..1)"><input type="number" step="0.05" min="0" max="1" value={slot.max} onInput={(e) => updSlot(slotIdx, (x) => { x.max = Number((e.target as HTMLInputElement).value); })} /></Field>
                </div>
                <CurveEditor curve={slot.curve} onChange={(c) => updSlot(slotIdx, (x) => { x.curve = c; })} />
              </section>
              </Lock>
            )}
            <ErrorList lines={errs} title="Diese Gruppe ist noch nicht gültig" />
          </div>
        )}
      </div>
    </>
  );
}
