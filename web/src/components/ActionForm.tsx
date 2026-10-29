import type { Action, ActionInfo, ActionParam, Group } from '../api';
import { useStore } from '../store';
import { defaultTarget, type TargetAction } from '../targets';
import { TargetEditor } from './TargetEditor';
import { Field } from './ui';

function defaultFor(p: ActionParam, groups: Group[]): unknown {
  switch (p.kind) {
    case 'slot': return 0;
    case 'group': return groups[0]?.id ?? '';
    case 'bool': return false;
    case 'number': return p.min ?? 0;
    case 'choice': return p.options?.[0] ?? '';
  }
}

export function ActionForm(props: { value: Action | undefined; actions: ActionInfo[]; groups: Group[]; onChange: (a: Action) => void; label?: string }) {
  const s = useStore();
  const value = props.value ?? { type: 'noop' };
  const info = props.actions.find((a) => a.type === value.type);
  // Unbekannter Typ (z. B. neuere Bridge): trotzdem anzeigen.
  const types = info ? props.actions : [...props.actions, { type: value.type, label: value.type, params: [] }];

  function setType(type: string) {
    if (type === 'target') {
      props.onChange({ type: 'target', target: defaultTarget(s.snapshot?.matrix), op: { op: 'mute', mode: 'toggle' } } as TargetAction);
      return;
    }
    const ai = props.actions.find((a) => a.type === type);
    const next: Action = { type };
    ai?.params.forEach((p) => { next[p.name] = defaultFor(p, props.groups); });
    props.onChange(next);
  }
  const setParam = (name: string, v: unknown) => props.onChange({ ...value, [name]: v });

  return (
    <div>
      <Field label={props.label ?? 'Aktion'}>
        <select value={value.type} onChange={(e) => setType((e.target as HTMLSelectElement).value)}>
          {types.map((a) => <option key={a.type} value={a.type}>{a.label}</option>)}
        </select>
      </Field>
      {value.type === 'target' && <TargetEditor value={value as TargetAction} matrix={s.snapshot?.matrix} onChange={props.onChange} />}
      {value.type !== 'target' && info?.params.map((p) => {
        const v = value[p.name];
        if (p.kind === 'slot') {
          return (
            <Field key={p.name} label="Slot">
              <select value={String(v ?? 0)} onChange={(e) => setParam(p.name, Number((e.target as HTMLSelectElement).value))}>
                {[0, 1, 2, 3].map((i) => <option key={i} value={i}>Slot {i + 1}</option>)}
              </select>
            </Field>
          );
        }
        if (p.kind === 'group') {
          const known = props.groups.some((g) => g.id === v);
          return (
            <Field key={p.name} label="Gruppe">
              <select value={String(v ?? '')} onChange={(e) => setParam(p.name, (e.target as HTMLSelectElement).value)}>
                {!known && <option value={String(v ?? '')}>Unbekannt: {String(v ?? '')}</option>}
                {props.groups.map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
              </select>
            </Field>
          );
        }
        if (p.kind === 'choice') {
          const labels: Record<string, string> = { direct: 'Direct (über das GoXLR)', wavelink: 'Wave Link', toggle: 'Umschalten' };
          return (
            <Field key={p.name} label={p.name === 'mode' ? 'Modus' : p.name}>
              <select value={String(v ?? p.options?.[0] ?? '')} onChange={(e) => setParam(p.name, (e.target as HTMLSelectElement).value)}>
                {(p.options ?? []).map((o) => <option key={o} value={o}>{labels[o] ?? o}</option>)}
              </select>
            </Field>
          );
        }
        if (p.kind === 'bool') {
          return (
            <label key={p.name} class="check field">
              <input type="checkbox" checked={Boolean(v)} onChange={(e) => setParam(p.name, (e.target as HTMLInputElement).checked)} />
              {p.name === 'muted' ? 'Stumm' : p.name}
            </label>
          );
        }
        const range = (p.max ?? 1) - (p.min ?? 0);
        return (
          <Field key={p.name} label={`${p.name === 'value' ? 'Wert' : p.name === 'delta' ? 'Schritt' : p.name} (${p.min ?? 0} bis ${p.max ?? 1})`}>
            <input type="number" min={p.min} max={p.max} step={range <= 2 ? 0.05 : 1} value={Number(v ?? 0)} onInput={(e) => setParam(p.name, Number((e.target as HTMLInputElement).value))} />
          </Field>
        );
      })}
    </div>
  );
}
