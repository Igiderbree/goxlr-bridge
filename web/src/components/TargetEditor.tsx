import type { Matrix } from '../api';
import {
  MUTE_LABEL, clickCell, covers, defaultOp, missingNames, validateTargetAction,
  type MuteMode, type TargetAction, type TargetOp, type TargetSel,
} from '../targets';
import { ErrorList, Field } from './ui';

/**
 * Ziel-Auswahl als Matrix (Kanäle × Mixe): Zelle anklicken, Zeilenkopf = Kanal (alle Mixe),
 * Spaltenkopf = Mix; im Modus „Zielgruppe“ schaltet ein Klick die Zelle an/ab.
 */
export function TargetEditor(props: { value: TargetAction; matrix: Matrix | undefined; onChange: (a: TargetAction) => void }) {
  const a = props.value;
  const m = props.matrix;
  const t = a.target;
  const setT = (target: TargetSel) => props.onChange({ ...a, target });
  const setOp = (op: TargetOp) => props.onChange({ ...a, op });
  const errors = [...validateTargetAction(a), ...missingNames(t, m).map((n) => `„${n}“ gibt es in Wave Link gerade nicht`)];
  const groupMode = t.kind === 'set';
  const pctIn = (v: number, set: (x: number) => void, label: string, min = 0) => (
    <Field label={label}>
      <input type="number" min={min} max={100} step={1} value={Math.round(v * 100)} onInput={(e) => set(Number((e.target as HTMLInputElement).value) / 100)} />
    </Field>
  );

  return (
    <div class="target-editor">
      <div class="row" style={{ gap: '12px', flexWrap: 'wrap' }}>
        <label class="check"><input type="radio" name="tgt-kind" checked={!groupMode} onChange={() => groupMode && setT(t.cells[0] ? { kind: 'cell', ...t.cells[0] } : { kind: 'row', channel: '' })} /> Zelle, Zeile oder Spalte</label>
        <label class="check"><input type="radio" name="tgt-kind" checked={groupMode} onChange={() => !groupMode && setT({ kind: 'set', cells: t.kind === 'cell' ? [{ channel: t.channel, mix: t.mix }] : [] })} /> Eigene Zielgruppe</label>
      </div>
      {!m || m.channels.length === 0 ? (
        <p class="hint">Keine Wave-Link-Matrix verfügbar (Wave Link nicht verbunden). Das gespeicherte Ziel bleibt erhalten.</p>
      ) : (
        <div style={{ overflowX: 'auto' }}>
          <table class="target-matrix" aria-label="Ziel auswählen">
            <thead>
              <tr>
                <th scope="col">Kanal \ Mix</th>
                {m.mixes.map((x) => {
                  const on = t.kind === 'column' && t.mix.trim().toLowerCase() === x.name.trim().toLowerCase();
                  return (
                    <th key={x.id} scope="col">
                      <button type="button" class={`tm-head${on ? ' on' : ''}`} disabled={groupMode} title="Ganzer Mix (Mix-Master)" aria-pressed={on} onClick={() => setT({ kind: 'column', mix: x.name })}>{x.name}</button>
                    </th>
                  );
                })}
              </tr>
            </thead>
            <tbody>
              {m.channels.map((c) => {
                const rowOn = t.kind === 'row' && t.channel.trim().toLowerCase() === c.name.trim().toLowerCase();
                return (
                  <tr key={c.id}>
                    <th scope="row">
                      <button type="button" class={`tm-head${rowOn ? ' on' : ''}`} disabled={groupMode} title="Kanal in allen Mixen (Kanal-Master)" aria-pressed={rowOn} onClick={() => setT({ kind: 'row', channel: c.name })}>{c.name}</button>
                    </th>
                    {m.mixes.map((x) => {
                      const exists = c.mixes.some((cm) => cm.id === x.id);
                      const on = covers(t, c.name, x.name);
                      return (
                        <td key={x.id} class="c">
                          {exists ? (
                            <button type="button" class={`tm-cell${on ? ' on' : ''}`} aria-pressed={on} aria-label={`${c.name} in ${x.name}`} onClick={() => setT(clickCell(t, c.name, x.name))}>{on ? '●' : '○'}</button>
                          ) : <span class="muted">–</span>}
                        </td>
                      );
                    })}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <p class="hint">Zeile = Kanal-Master in Wave Link (wirkt in allen Mixen), Spalte = Mix-Master. Ziele werden über ihre Namen in Wave Link gefunden.</p>

      <Field label="Operation">
        <select value={a.op.op} onChange={(e) => setOp(defaultOp((e.target as HTMLSelectElement).value as TargetOp['op']))}>
          <option value="mute">Stumm</option>
          <option value="set">Wert setzen</option>
          <option value="step">Relativ ändern (Encoder: je Rastung)</option>
          <option value="toggle2">Zwischen zwei Werten wechseln</option>
        </select>
      </Field>
      {a.op.op === 'mute' && (
        <Field label="Verhalten">
          <select value={a.op.mode} onChange={(e) => setOp({ op: 'mute', mode: (e.target as HTMLSelectElement).value as MuteMode })}>
            {(Object.keys(MUTE_LABEL) as MuteMode[]).map((k) => <option key={k} value={k}>{MUTE_LABEL[k]}</option>)}
          </select>
        </Field>
      )}
      {a.op.op === 'set' && pctIn(a.op.value, (v) => setOp({ op: 'set', value: v }), 'Wert in %')}
      {a.op.op === 'step' && pctIn(a.op.delta, (v) => setOp({ op: 'step', delta: v }), 'Schritt in % (negativ = leiser)', -100)}
      {a.op.op === 'toggle2' && (
        <div class="row" style={{ gap: '12px' }}>
          {pctIn(a.op.a, (v) => a.op.op === 'toggle2' && setOp({ ...a.op, a: v }), 'Wert A in %')}
          {pctIn(a.op.b, (v) => a.op.op === 'toggle2' && setOp({ ...a.op, b: v }), 'Wert B in %')}
        </div>
      )}
      {a.op.op === 'mute' && (
        <>
          <label class="check field">
            <input type="checkbox" checked={!!a.long_press_all} onChange={(e) => props.onChange({ ...a, long_press_all: (e.target as HTMLInputElement).checked })} />
            Lang drücken (0,5 s) = überall stumm <span class="muted">(wie am GoXLR; kurz drücken wirkt dann beim Loslassen)</span>
          </label>
          <Field label="Direct Monitoring beim Stummschalten">
            <select
              value={a.direct_monitor === true ? 'yes' : a.direct_monitor === false ? 'no' : 'auto'}
              onChange={(e) => { const v = (e.target as HTMLSelectElement).value; props.onChange({ ...a, direct_monitor: v === 'yes' ? true : v === 'no' ? false : null }); }}
            >
              <option value="auto">Standard (mit, wenn überall stumm)</option>
              <option value="yes">Immer mit stummschalten</option>
              <option value="no">Nie (nur Wave Link)</option>
            </select>
          </Field>
        </>
      )}
      <ErrorList lines={errors} title="Ziel prüfen" />
    </div>
  );
}
