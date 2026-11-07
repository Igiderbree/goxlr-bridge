import { useState } from 'preact/hooks';
import { api, errorLines, type Action, type Config } from '../api';
import { confirmDialog } from '../components/Dialog';
import { parseHex, DraftInput } from '../components/LedEditor';
import { Loading, PageHeader } from '../components/ui';
import { ENCODERS, encX, items, tracks } from '../deviceLayout';
import {
  applyToAllButtons, buttonLook, defaultColours, deleteTemplate, extraColour, kindOf, lightingOf, loadTemplate, readableOn, resetElements, roleOf,
  saveTemplate, setElementField, templateNameError, type Defaults, type LightElement, type Lighting, type OffStyle, type PreviewState,
} from '../lighting';
import { edit, notify, useStore, working } from '../store';

const STATES: { id: PreviewState; label: string }[] = [
  { id: 'off', label: 'Aus' },
  { id: 'on', label: 'An' },
  { id: 'mixed', label: 'Teilweise' },
  { id: 'blink', label: 'Blinkend' },
];

const OFF_STYLES: { id: OffStyle; label: string }[] = [
  { id: 'dimmed', label: 'Aus-Farbe gedimmt' },
  { id: 'bright', label: 'Aus-Farbe hell' },
  { id: 'dark', label: 'Dunkel' },
];

const TEST_STATES = [
  { id: 'auto', label: 'wirklicher Zustand' },
  { id: 'on', label: 'alle an' },
  { id: 'off', label: 'alle aus' },
  { id: 'blink', label: 'alle blinkend' },
] as const;

const update = (f: (l: Lighting) => void) => edit((c: Config) => {
  c.lighting = lightingOf(c);
  f(c.lighting);
});

/** Farbwähler und Hex-Feld; `value` leer = der angegebene Standard gilt. */
function ColourField(props: { label: string; value?: string; fallback: string; onChange: (v: string | undefined) => void; required?: boolean }) {
  const shown = props.value ?? props.fallback;
  return (
    <div class="light-field">
      <span class="light-label">{props.label}</span>
      <input type="color" value={shown.toLowerCase()} aria-label={`${props.label}: Farbwähler`} onInput={(e) => props.onChange((e.target as HTMLInputElement).value.toUpperCase())} />
      <DraftInput value={shown} parse={parseHex} onCommit={(v) => props.onChange(v)} label={`${props.label}: Hex`} width="86px" mono />
      {!props.required && (props.value
        ? <button type="button" class="btn-small" onClick={() => props.onChange(undefined)}>Standard</button>
        : <span class="muted light-default">Standard</span>)}
    </div>
  );
}

function Editor(props: { name: string; title: string; action?: Action; light: Lighting; defaults: Defaults }) {
  const { name, title, action, light, defaults } = props;
  const el: LightElement = light.elements[name] ?? {};
  const set = <K extends keyof LightElement>(f: K, v: LightElement[K] | undefined) => update((l) => setElementField(l, name, f, v));
  const kind = kindOf(name);
  const s = light.scheme;

  if (kind === 'fader') {
    return (
      <>
        <h2>{title}</h2>
        <p>Die Fader-Leisten haben eigene Einstellungen je Slot, Gruppe und global, mit Vorlagen und Gerätetest.</p>
        <a href="#/licht">Zu Licht &amp; Anzeige</a>
      </>
    );
  }
  if (kind === 'logo') {
    return (
      <>
        <h2>{title}</h2>
        <ColourField label="Farbe" value={el.on} fallback={s.accent} onChange={(v) => set('on', v)} />
        <p class="hint">Im Utility heißt das „Accent“. Die Innenbeleuchtung bekommt dieselbe Farbe.</p>
      </>
    );
  }
  if (kind === 'scribble') {
    return (
      <>
        <h2>{title}</h2>
        <ColourField label="Hintergrund" value={el.on} fallback={defaults.slot ?? s.accent} onChange={(v) => set('on', v)} />
        <p class="hint">Standard ist die Farbe des Slots aus der aktiven Fadergruppe.</p>
      </>
    );
  }
  if (kind === 'encoder') {
    return (
      <>
        <h2>{title}</h2>
        <ColourField label="Aktiv" value={el.on} fallback={s.accent} onChange={(v) => set('on', v)} />
        <ColourField label="Inaktiv" value={el.off} fallback={s.accent} onChange={(v) => set('off', v)} />
        <ColourField label="Knopf" value={el.knob} fallback={s.accent} onChange={(v) => set('knob', v)} />
        <p class="hint">Die Bridge hält die Encoder auf Stellung 0. Welcher Teil des Rings dann „Aktiv“ zeigt, siehst du im Gerätetest.</p>
      </>
    );
  }

  const role = roleOf(action);
  const def = defaultColours(s, action, defaults);
  const applyAll = async () => {
    if (await confirmDialog({ title: 'Auf alle Tasten anwenden?', body: 'Die Farben dieser Taste ersetzen die Einstellungen aller 24 Tasten. Erst „Speichern“ macht es dauerhaft.', confirmLabel: 'Anwenden' })) {
      update((l) => applyToAllButtons(l, name));
    }
  };
  return (
    <>
      <h2>{title}</h2>
      {role === 'none' ? (
        <>
          <p class="muted">Diese Taste hat keine Belegung.</p>
          <div class="light-field">
            <span class="light-label">Anzeige</span>
            <select value={el.on && el.fixed !== 'off' ? 'on' : 'off'} onChange={(e) => {
              const on = (e.target as HTMLSelectElement).value === 'on';
              update((l) => {
                setElementField(l, name, 'fixed', on ? 'on' : undefined);
                setElementField(l, name, 'on', on ? (el.on ?? s.accent) : undefined);
              });
            }}>
              <option value="off">Aus</option>
              <option value="on">Feste Farbe</option>
            </select>
          </div>
          {el.on && el.fixed !== 'off' && <ColourField label="Farbe" value={el.on} fallback={s.accent} required onChange={(v) => set('on', v)} />}
        </>
      ) : (
        <>
          <p class="muted">Wann die Taste an ist, entscheidet ihre Belegung; hier stellst du nur die Farben ein.</p>
          <ColourField label={role === 'mute' ? 'An (stumm)' : 'An'} value={el.on} fallback={def.on} onChange={(v) => set('on', v)} />
          <ColourField label="Aus" value={el.off} fallback={def.off} onChange={(v) => set('off', v)} />
          <div class="light-field">
            <span class="light-label">Wenn aus</span>
            <select value={el.off_style ?? ''} onChange={(e) => { const v = (e.target as HTMLSelectElement).value; set('off_style', v ? v as OffStyle : undefined); }}>
              <option value="">Wie im Farbschema</option>
              {OFF_STYLES.map((o) => <option key={o.id} value={o.id}>{o.label}</option>)}
            </select>
          </div>
          {role === 'mute' && <>
            <ColourField label="Teilweise stumm" value={el.mixed} fallback={s.mixed} onChange={(v) => set('mixed', v)} />
            <ColourField label="Blinkend, zweite Farbe" value={el.blink2} fallback="#000000" onChange={(v) => set('blink2', v)} />
          </>}
        </>
      )}
      <div class="row" style={{ marginTop: '12px' }}>
        <button type="button" onClick={() => void applyAll()}>Auf alle Tasten anwenden</button>
      </div>
    </>
  );
}

const ELEMENT_LABEL: Record<string, string> = {
  Logo: 'Logo', EncoderPitch: 'Encoder Pitch', EncoderGender: 'Encoder Gender', EncoderReverb: 'Encoder Reverb', EncoderEcho: 'Encoder Echo',
  Scribble1: 'Scribble 1', Scribble2: 'Scribble 2', Scribble3: 'Scribble 3', Scribble4: 'Scribble 4',
  Fader1: 'Fader-Leiste 1', Fader2: 'Fader-Leiste 2', Fader3: 'Fader-Leiste 3', Fader4: 'Fader-Leiste 4',
};

export function ColoursView() {
  const s = useStore();
  const cfg = working(s);
  const [sel, setSel] = useState('MicrophoneMute');
  const [state, setState] = useState<PreviewState>('off');
  const [tplName, setTplName] = useState('');
  const [testState, setTestState] = useState<(typeof TEST_STATES)[number]['id']>('auto');
  if (!cfg) return (<><PageHeader title="Farben" /><Loading /></>);

  const light = lightingOf(cfg);
  const slots = s.snapshot?.slots ?? [];
  const defaultsFor = (name: string): Defaults => {
    const a = cfg.buttons[name] as (Action & { id?: string; slot?: number }) | undefined;
    const scribble = /^Scribble(\d)$/.exec(name);
    const i = scribble ? Number(scribble[1]) - 1 : a?.slot;
    const group = a?.type === 'group.select' ? cfg.groups.find((g) => g.id === a.id)?.color ?? undefined : undefined;
    return { group, slot: i === undefined ? undefined : slots[i]?.color ?? undefined };
  };
  const look = (name: string) => buttonLook(light, name, cfg.buttons[name], state, defaultsFor(name));
  const nameOfItem = items.find((i) => i.name === sel)?.title ?? ELEMENT_LABEL[sel] ?? sel;
  const key = (e: KeyboardEvent, f: () => void) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); f(); } };
  const tplErr = templateNameError(light, tplName);

  async function test() {
    try {
      const r = await api.lightingTest(light, testState);
      notify(`Farben ${r.seconds} Sekunden am Gerät (noch nicht gespeichert)`);
    } catch (e) { notify(errorLines(e)[0] ?? 'Fehler'); }
  }

  /** Ein anklickbares Element ohne Tastenzustand. */
  const plain = (name: string, shape: (fill: string | undefined, fg: string | undefined) => preact.ComponentChildren) => {
    const c = extraColour(light, name) ?? defaultsFor(name).slot ?? undefined;
    return (
      <g key={name} class={`dv-btn${sel === name ? ' selected' : ''}`} role="button" tabIndex={0} aria-pressed={sel === name} aria-label={ELEMENT_LABEL[name]}
        onClick={() => setSel(name)} onKeyDown={(e) => key(e, () => setSel(name))}>
        <title>{ELEMENT_LABEL[name]}</title>
        {shape(c, c ? readableOn(c) : undefined)}
      </g>
    );
  };

  return (
    <>
      <PageHeader title="Farben" />
      <div class="grid split-grid">
        <section class="panel">
          <div class="row" role="radiogroup" aria-label="Vorschau-Zustand" style={{ gap: '12px', flexWrap: 'wrap', marginBottom: '8px' }}>
            <span class="muted">Vorschau:</span>
            {STATES.map((o) => (
              <label key={o.id} class="check" style={{ display: 'inline-flex', flexDirection: 'row' }}>
                <input type="radio" name="light-state" checked={state === o.id} onChange={() => setState(o.id)} /> <span>{o.label}</span>
              </label>
            ))}
          </div>
          <svg class="device-svg" viewBox="0 0 740 390" role="group" aria-label="GoXLR-Schema. Element auswählen, um die Farbe zu bearbeiten.">
            {tracks.map((t, i) => (
              <g key={t.x}>
                {plain(`Scribble${i + 1}`, (fill, fg) => <>
                  <rect x={t.x - 18} y={6} width={56} height={20} rx={3} style={fill ? { fill } : undefined} />
                  <text x={t.x + 10} y={20} style={fg ? { fill: fg } : undefined}>{i + 1}</text>
                </>)}
                <g class={`dv-btn${sel === `Fader${i + 1}` ? ' selected' : ''}`} role="button" tabIndex={0} aria-pressed={sel === `Fader${i + 1}`} aria-label={ELEMENT_LABEL[`Fader${i + 1}`]}
                  onClick={() => setSel(`Fader${i + 1}`)} onKeyDown={(e) => key(e, () => setSel(`Fader${i + 1}`))}>
                  <title>{ELEMENT_LABEL[`Fader${i + 1}`]}</title>
                  <rect x={t.x} y={32} width={20} height={160} rx={4} />
                </g>
              </g>
            ))}
            {items.map((it) => {
              const v = look(it.name);
              return (
                <g key={it.name} class={`dv-btn${sel === it.name ? ' selected' : ''}`} role="button" tabIndex={0} aria-pressed={sel === it.name} aria-label={it.title}
                  onClick={() => setSel(it.name)} onKeyDown={(e) => key(e, () => setSel(it.name))}>
                  <title>{it.title}</title>
                  <rect class={v.blink ? 'light-blink' : undefined} x={it.x} y={it.y} width={it.w} height={it.h} rx={4}
                    style={v.fill ? { fill: v.fill, fillOpacity: v.dim ? 0.35 : 1 } : { fill: 'none', strokeDasharray: '3 3' }} />
                  <text x={it.x + it.w / 2} y={it.y + it.h / 2 + 4} style={v.fill && !v.dim ? { fill: readableOn(v.fill) } : undefined}>{it.label}</text>
                </g>
              );
            })}
            {ENCODERS.map((n, i) => plain(`Encoder${n}`, (fill, fg) => <>
              <circle cx={encX(i)} cy={70} r={30} style={fill ? { fill } : undefined} />
              <text x={encX(i)} y={74} style={fg ? { fill: fg } : undefined}>{n}</text>
            </>))}
            {plain('Logo', (fill, fg) => <>
              <rect x={28} y={330} width={264} height={36} rx={4} style={fill ? { fill } : undefined} />
              <text x={160} y={352} style={fg ? { fill: fg } : undefined}>Logo</text>
            </>)}
          </svg>
          <p class="hint">Klick auf ein Element wählt es aus. Gestrichelt = leuchtet nicht. Die Änderungen gelten erst nach „Speichern“ oben; „Am Gerät testen“ zeigt sie vorher.</p>
          <h3>Am Gerät testen</h3>
          <div class="row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <select value={testState} aria-label="Zustand im Test" onChange={(e) => setTestState((e.target as HTMLSelectElement).value as typeof testState)}>
              {TEST_STATES.map((o) => <option key={o.id} value={o.id}>Tasten: {o.label}</option>)}
            </select>
            <button type="button" onClick={() => void test()}>10 Sekunden am Gerät zeigen</button>
            <button type="button" onClick={() => void api.lightingTestStop()}>Test beenden</button>
          </div>
        </section>

        <div class="grid" style={{ gridTemplateColumns: 'minmax(0, 1fr)', alignItems: 'start' }}>
          <section class="panel">
            <Editor name={sel} title={nameOfItem} action={cfg.buttons[sel]} light={light} defaults={defaultsFor(sel)} />
          </section>

          <section class="panel">
            <h2>Farbschema</h2>
            <p class="hint">Gilt für alles, was nicht einzeln eingestellt ist.</p>
            <ColourField label="Akzent" value={light.scheme.accent} fallback="#4C8DFF" required onChange={(v) => v && update((l) => { l.scheme.accent = v; })} />
            <ColourField label="Stumm" value={light.scheme.muted} fallback="#FF3B30" required onChange={(v) => v && update((l) => { l.scheme.muted = v; })} />
            <ColourField label="Teilweise stumm" value={light.scheme.mixed} fallback="#FF9F0A" required onChange={(v) => v && update((l) => { l.scheme.mixed = v; })} />
            <ColourField label="Tasten ohne Zustand" value={light.scheme.neutral} fallback="#8A8F98" required onChange={(v) => v && update((l) => { l.scheme.neutral = v; })} />
            <div class="light-field">
              <span class="light-label">Wenn aus</span>
              <select value={light.scheme.off_style} onChange={(e) => update((l) => { l.scheme.off_style = (e.target as HTMLSelectElement).value as OffStyle; })}>
                {OFF_STYLES.map((o) => <option key={o.id} value={o.id}>{o.label}</option>)}
              </select>
            </div>
            <div class="row" style={{ marginTop: '12px' }}>
              <button type="button" disabled={Object.keys(light.elements).length === 0} onClick={() => update(resetElements)}>Alle Einzelfarben entfernen</button>
            </div>
          </section>

          <section class="panel">
            <h2>Vorlagen</h2>
            <div class="row" style={{ gap: '8px', flexWrap: 'wrap' }}>
              <input type="text" value={tplName} maxLength={40} placeholder="Name" aria-label="Name der Vorlage" onInput={(e) => setTplName((e.target as HTMLInputElement).value)} />
              <button type="button" disabled={tplErr !== null} onClick={() => { update((l) => saveTemplate(l, tplName)); setTplName(''); }}>Aktuelle Farben speichern</button>
            </div>
            {Object.keys(light.templates).length === 0 ? <p class="muted">Noch keine Vorlagen.</p> : (
              <ul class="light-templates">
                {Object.keys(light.templates).map((n) => (
                  <li key={n}>
                    <span>{n}</span>
                    <button type="button" class="btn-small" onClick={() => update((l) => loadTemplate(l, n))}>Laden</button>
                    <button type="button" class="btn-small" onClick={() => update((l) => deleteTemplate(l, n))}>Löschen</button>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
      </div>
    </>
  );
}
