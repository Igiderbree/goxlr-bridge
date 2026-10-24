import type { ScribbleMode } from '../api';
import { ColorField, Field, Loading, PageHeader } from '../components/ui';
import { edit, useStore, working } from '../store';

const SCRIBBLE: { id: ScribbleMode; label: string; hint: string }[] = [
  { id: 'name', label: 'Name', hint: 'Slot-Name' },
  { id: 'group', label: 'Gruppe', hint: 'Name der aktiven Gruppe' },
  { id: 'value', label: 'Wert', hint: 'aktueller Pegel' },
];

export function DisplayView() {
  const s = useStore();
  const cfg = working(s);
  if (!cfg) return (<><PageHeader title="Licht & Anzeige" /><Loading /></>);
  const b = cfg.display.brightness;
  const setB = (v: number) => edit((c) => { c.display.brightness = Math.min(100, Math.max(0, Math.round(v))); });

  return (
    <>
      <PageHeader title="Licht & Anzeige" />
      <div class="grid grid-2">
        <section class="panel">
          <h2>Helligkeit</h2>
          <Field label="Helligkeit (0 bis 100)">
            <div class="row">
              <input type="range" min="0" max="100" value={b} style={{ flex: 1 }} aria-label="Helligkeit Regler" onInput={(e) => setB(Number((e.target as HTMLInputElement).value))} />
              <input type="number" min="0" max="100" value={b} style={{ width: '72px' }} aria-label="Helligkeit Wert" onInput={(e) => setB(Number((e.target as HTMLInputElement).value))} />
            </div>
          </Field>
        </section>
        <section class="panel">
          <h2>Scribble-Anzeige</h2>
          <fieldset style={{ border: 0, padding: 0, margin: 0 }}>
            <legend class="field-label">Inhalt</legend>
            {SCRIBBLE.map((o) => (
              <label key={o.id} class="check field" style={{ display: 'flex' }}>
                <input type="radio" name="scribble" checked={cfg.display.scribble === o.id} onChange={() => edit((c) => { c.display.scribble = o.id; })} />
                <span>{o.label} <span class="muted">({o.hint})</span></span>
              </label>
            ))}
          </fieldset>
        </section>
      </div>
      <section class="panel">
        <h2>Farben</h2>
        <p class="hint">Ohne eigene Farbe erbt ein Slot die Gruppenfarbe.</p>
        {cfg.groups.map((g, gi) => (
          <div key={g.id} style={{ borderTop: gi ? '1px solid var(--border)' : 'none', paddingTop: gi ? '12px' : 0, marginTop: gi ? '12px' : 0 }}>
            <h3>{g.name || g.id}</h3>
            <div class="form-grid">
              <ColorField label="Gruppe" value={g.color} onChange={(v) => edit((c) => { const t = c.groups[gi]; if (t) t.color = v; })} />
              {g.slots.map((sl, si) => (
                <ColorField key={si} label={`Slot ${si + 1}`} value={sl.color} fallback={g.color} onChange={(v) => edit((c) => { const t = c.groups[gi]?.slots[si]; if (t) t.color = v; })} />
              ))}
            </div>
          </div>
        ))}
      </section>
    </>
  );
}
