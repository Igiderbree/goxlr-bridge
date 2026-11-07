import { useEffect, useState } from 'preact/hooks';
import { api, errorLines, type ColourStop, type FaderLed, type FaderStyle, type LedMode, type LedSource, type MeterTune } from '../api';
import {
  DEFAULT_METER, meterFill, meterOf,
  BUILTIN_TEMPLATES, MAX_STOPS, addTemplate, applyTemplate, cloneLed, ledColours, lerpColour, removeTemplate, renameTemplate,
  sameLed, styleIsMeter, validateLed,
} from '../ledlogic';
import { edit, working, useStore } from '../store';
import { confirmDialog } from './Dialog';
import { FaderLedBar } from './FaderLedBar';
import { ErrorList } from './ui';

export const STYLES: { id: FaderStyle; label: string; hint: string }[] = [
  { id: 'gradient', label: 'Verlauf', hint: 'Die Hardware blendet von Farbe 1 (unten) nach Farbe 2 (oben) über.' },
  { id: 'meter', label: 'Meter', hint: 'Zwei Farben, die Leiste zeigt den GoXLR-eigenen Pegel des Kanals.' },
  { id: 'gradient_meter', label: 'Verlauf + Meter', hint: 'Verlauf, die Leiste zeigt den GoXLR-eigenen Pegel.' },
  { id: 'two_colour', label: 'Zwei Farben', hint: 'Untere Hälfte Farbe 1, obere Hälfte Farbe 2; die Leiste zeigt die Faderposition.' },
];

/** Textfeld mit lokalem Entwurf: uebernimmt nur gueltige Eingaben, zeigt sonst den Fehlerzustand. */
export function DraftInput(props: {
  value: string;
  parse: (s: string) => string | null | undefined;
  onCommit: (s: string) => void;
  label: string;
  width: string;
  mono?: boolean;
  inputMode?: 'decimal';
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const shown = draft ?? props.value;
  const invalid = draft !== null && props.parse(draft) === null;
  return (
    <input
      type="text"
      class={props.mono ? 'mono' : undefined}
      value={shown}
      aria-label={props.label}
      aria-invalid={invalid ? 'true' : undefined}
      inputMode={props.inputMode}
      style={{ width: props.width, borderColor: invalid ? 'var(--err)' : undefined }}
      onInput={(e) => {
        const v = (e.target as HTMLInputElement).value;
        setDraft(v);
        const ok = props.parse(v);
        if (ok != null) props.onCommit(ok);
      }}
      onBlur={() => setDraft(null)}
    />
  );
}

export const parseHex = (s: string) => {
  const t = s.trim().startsWith('#') ? s.trim() : `#${s.trim()}`;
  return /^#[0-9a-fA-F]{6}$/.test(t) ? t.toUpperCase() : null;
};
const parsePos = (s: string) => {
  const n = Number(s.replace(',', '.'));
  return s.trim() !== '' && Number.isFinite(n) && n >= 0 && n <= 1 ? String(n) : null;
};

function StopsEditor(props: { led: FaderLed; set: (l: FaderLed) => void }) {
  const { led } = props;
  const stops = led.stops;
  const setStops = (st: ColourStop[]) => props.set({ ...led, stops: st });
  const upd = (i: number, p: Partial<ColourStop>) => setStops(stops.map((s, j) => (j === i ? { ...s, ...p } : s)));
  const effective = (i: number) => led.mode === 'static' && stops.length > 2 && i > 0 && i < stops.length - 1;

  function add() {
    if (stops.length >= MAX_STOPS) return;
    if (stops.length < 2) return setStops([...stops, { pos: 1, color: '#FF0000' }]);
    // in die groesste Luecke einfuegen, Farbe aus den Nachbarn mischen
    let bi = 0;
    for (let i = 1; i < stops.length; i++) if (stops[i]!.pos - stops[i - 1]!.pos > stops[bi + 1]!.pos - stops[bi]!.pos) bi = i - 1;
    const a = stops[bi]!;
    const b = stops[bi + 1]!;
    const mid: ColourStop = { pos: Math.round(((a.pos + b.pos) / 2) * 1000) / 1000, color: lerpColour(a.color, b.color, 0.5) };
    setStops([...stops.slice(0, bi + 1), mid, ...stops.slice(bi + 1)]);
  }

  if (stops.length === 0) {
    return (
      <div>
        <p class="hint">Keine Stützpunkte: Die Leiste ist einfarbig in der Gruppen- bzw. Slotfarbe.</p>
        <button type="button" class="small" onClick={() => setStops([{ pos: 0, color: '#00FF00' }, { pos: 1, color: '#FF0000' }])}>
          Stützpunkte anlegen
        </button>
      </div>
    );
  }
  return (
    <div>
      <table class="pts-table stops-table">
        <thead>
          <tr><th>Nr.</th><th>Position (0 bis 1)</th><th>Farbe</th><th>Hex</th><th /></tr>
        </thead>
        <tbody>
          {stops.map((s, i) => (
            <tr key={i} class={effective(i) ? 'inactive' : undefined}>
              <td class="muted">{i + 1}</td>
              <td>
                <DraftInput value={String(s.pos)} parse={parsePos} onCommit={(v) => upd(i, { pos: Number(v) })} label={`Stützpunkt ${i + 1}: Position`} width="72px" inputMode="decimal" />
              </td>
              <td>
                <input type="color" aria-label={`Stützpunkt ${i + 1}: Farbe`} value={/^#[0-9a-fA-F]{6}$/.test(s.color) ? s.color.toLowerCase() : '#808080'} onInput={(e) => upd(i, { color: (e.target as HTMLInputElement).value.toUpperCase() })} />
              </td>
              <td>
                <DraftInput value={s.color} parse={parseHex} onCommit={(v) => upd(i, { color: v })} label={`Stützpunkt ${i + 1}: Hex-Farbe`} width="96px" mono />
              </td>
              <td>
                <button type="button" class="small" disabled={stops.length <= 2} aria-label={`Stützpunkt ${i + 1} entfernen`} onClick={() => setStops(stops.filter((_, j) => j !== i))}>Entfernen</button>
                {effective(i) && <span class="hint"> wirkt im Modus Statisch nicht</span>}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <div class="row" style={{ marginTop: '8px' }}>
        <button type="button" class="small" disabled={stops.length >= MAX_STOPS} onClick={add}>Stützpunkt hinzufügen</button>
        <button type="button" class="small" onClick={() => setStops([])}>Einfarbig (Stützpunkte leeren)</button>
        <span class="hint">{stops.length} von {MAX_STOPS}, Positionen streng aufsteigend</span>
      </div>
    </div>
  );
}

function Templates(props: { led: FaderLed; set: (l: FaderLed) => void }) {
  const s = useStore();
  const cfg = working(s);
  const custom = cfg?.led_templates ?? [];
  const [sel, setSel] = useState('');
  const [name, setName] = useState('');
  const [renaming, setRenaming] = useState<string | null>(null);
  const [newName, setNewName] = useState('');
  const all = [...BUILTIN_TEMPLATES, ...custom];
  const chosen = all.find((t) => t.id === sel);
  const active = all.find((t) => sameLed(t.led, props.led));

  async function remove(id: string, label: string) {
    const ok = await confirmDialog({ title: 'Vorlage löschen', body: [`Die Vorlage „${label}“ wird aus dem Entwurf entfernt.`], confirmLabel: 'Löschen', danger: true });
    if (ok) edit((c) => { c.led_templates = removeTemplate(c.led_templates ?? [], id); });
  }

  return (
    <div>
      <div class="row">
        <label class="field" style={{ marginBottom: 0, flex: '1 1 240px' }}>
          <span class="field-label">Vorlage</span>
          <select value={sel} onChange={(e) => setSel((e.target as HTMLSelectElement).value)}>
            <option value="">Vorlage wählen …</option>
            <optgroup label="Fertige Vorlagen">
              {BUILTIN_TEMPLATES.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
            </optgroup>
            {custom.length > 0 && (
              <optgroup label="Eigene Vorlagen">
                {custom.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
              </optgroup>
            )}
          </select>
        </label>
        <button type="button" style={{ alignSelf: 'flex-end' }} disabled={!chosen} onClick={() => chosen && props.set(applyTemplate(chosen, props.led))}>Anwenden</button>
      </div>
      <p class="hint">Anwenden kopiert die Werte; spätere Änderungen an der Vorlage ändern die Einstellung nicht. {active ? `Entspricht gerade: ${active.name}.` : 'Entspricht keiner Vorlage.'}</p>
      <div class="row">
        <label class="field" style={{ marginBottom: 0, flex: '1 1 240px' }}>
          <span class="field-label">Aktuelle Einstellung als eigene Vorlage speichern</span>
          <input type="text" value={name} placeholder="Name der Vorlage" onInput={(e) => setName((e.target as HTMLInputElement).value)} />
        </label>
        <button
          type="button"
          style={{ alignSelf: 'flex-end' }}
          disabled={!name.trim() || validateLed(props.led).length > 0}
          onClick={() => { const n = name; setName(''); edit((c) => { c.led_templates = addTemplate(c.led_templates ?? [], n, cloneLed(props.led)); }); }}
        >
          Speichern
        </button>
      </div>
      {custom.length > 0 && (
        <table style={{ marginTop: '8px' }}>
          <thead><tr><th>Eigene Vorlagen</th><th /></tr></thead>
          <tbody>
            {custom.map((t) => (
              <tr key={t.id}>
                <td>
                  {renaming === t.id ? (
                    <input type="text" value={newName} aria-label="Neuer Name" onInput={(e) => setNewName((e.target as HTMLInputElement).value)} />
                  ) : t.name}
                </td>
                <td class="row end" style={{ borderBottom: 0 }}>
                  {renaming === t.id ? (
                    <>
                      <button type="button" class="small" disabled={!newName.trim()} onClick={() => { const n = newName; setRenaming(null); edit((c) => { c.led_templates = renameTemplate(c.led_templates ?? [], t.id, n); }); }}>Übernehmen</button>
                      <button type="button" class="small" onClick={() => setRenaming(null)}>Abbrechen</button>
                    </>
                  ) : (
                    <>
                      <button type="button" class="small" onClick={() => { setRenaming(t.id); setNewName(t.name); }}>Umbenennen</button>
                      <button type="button" class="small" onClick={() => void remove(t.id, t.name)}>Löschen</button>
                    </>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

const TEST_SECONDS = 12;

function TestBox(props: { led: FaderLed; slot: number }) {
  const [slot, setSlot] = useState(props.slot);
  const [sweep, setSweep] = useState(true);
  const [errors, setErrors] = useState<string[]>([]);
  const [left, setLeft] = useState(0);
  useEffect(() => setSlot(props.slot), [props.slot]);
  useEffect(() => {
    if (left <= 0) return;
    const t = setTimeout(() => setLeft((n) => n - 1), 1000);
    return () => clearTimeout(t);
  }, [left]);
  const invalid = validateLed(props.led).length > 0;

  async function start() {
    setErrors([]);
    try {
      await api.ledTest(slot, props.led, sweep);
      setLeft(TEST_SECONDS);
    } catch (e) {
      setErrors(errorLines(e));
    }
  }
  async function stop() {
    setErrors([]);
    try {
      await api.ledTestStop();
      setLeft(0);
    } catch (e) {
      setErrors(errorLines(e));
    }
  }
  return (
    <div>
      <div class="row">
        <label class="field" style={{ marginBottom: 0 }}>
          <span class="field-label">Fader am Gerät</span>
          <select value={slot} onChange={(e) => setSlot(Number((e.target as HTMLSelectElement).value))} style={{ width: '104px' }}>
            {[0, 1, 2, 3].map((i) => <option key={i} value={i}>Slot {i + 1}</option>)}
          </select>
        </label>
        <label class="check" style={{ alignSelf: 'flex-end', minHeight: '32px' }}>
          <input type="checkbox" checked={sweep} onChange={(e) => setSweep((e.target as HTMLInputElement).checked)} />
          <span>Fader dabei hoch- und runterfahren</span>
        </label>
      </div>
      <div class="row" style={{ marginTop: '8px' }}>
        <button type="button" class="primary" disabled={invalid} onClick={() => void start()}>Am Gerät testen</button>
        <button type="button" onClick={() => void stop()}>Test beenden</button>
        <span class="muted" role="status">{left > 0 ? `Test läuft, noch ${left} s` : ''}</span>
      </div>
      <p class="hint">Zeigt die Darstellung {TEST_SECONDS} s lang am Gerät und überschreibt die Konfiguration des Slots nur vorübergehend. Mit der Fahrt bewegt sich der Motorfader.</p>
      <ErrorList lines={errors} title="Test nicht möglich" />
    </div>
  );
}

/**
 * Vollstaendiger Editor fuer eine FaderLed-Konfiguration mit Vorschau, Vorlagen und Geraetetest.
 * `disabled`: Werte nur anzeigen (geerbt); Vorlagen und Test bleiben nutzbar, wo sinnvoll.
 */
export function LedEditor(props: {
  led: FaderLed;
  onChange: (l: FaderLed) => void;
  base?: string | null;
  testSlot: number;
  disabled?: boolean;
  idPrefix: string;
}) {
  const { led, disabled } = props;
  const [pv, setPv] = useState(75);
  const errors = validateLed(led);
  const set = (p: Partial<FaderLed>) => props.onChange({ ...led, ...p });
  const c = ledColours(led, props.base, pv / 100);
  const MODES: { id: LedMode; label: string }[] = [
    { id: 'static', label: 'Statisch' },
    { id: 'relative', label: 'Relativ' },
  ];
  const grp = `${props.idPrefix}`;

  return (
    <div class="led-editor">
      <div class="led-preview">
        <FaderLedBar led={led} base={props.base} value={pv / 100} height={224} label="Vorschau" />
        <div class="led-preview-side">
          <label class="field">
            <span class="field-label">Vorschauwert: {pv} %</span>
            <input type="range" min="0" max="100" value={pv} onInput={(e) => setPv(Number((e.target as HTMLInputElement).value))} aria-label="Vorschauwert" />
          </label>
          <dl class="kv">
            <dt>Farbe 1 (unten)</dt><dd><span class="swatch" style={{ '--swatch': c.one } as never} /> <span class="mono">{c.one}</span></dd>
            <dt>Farbe 2 (oben)</dt><dd><span class="swatch" style={{ '--swatch': c.two } as never} /> <span class="mono">{c.two}</span></dd>
          </dl>
          <p class="hint">
            Die Leiste leuchtet bis zur Position, hier der Vorschauwert.
            {led.mode === 'relative' && led.source === 'level' ? ' Im Betrieb bestimmt der Wave-Link-Pegel die Farbe, die Position nur die Länge; die Vorschau nutzt dafür denselben Regler.' : ''}
            {styleIsMeter(led.style) ? ' Am Gerät zeigt dieser Stil den GoXLR-eigenen Pegel, nicht die Faderposition und nicht den Pegel aus Wave Link.' : ''}
          </p>
        </div>
      </div>

      <fieldset class="plain" disabled={disabled}>
        <legend class="field-label">Anzeigestil</legend>
        <div class="choice-grid">
          {STYLES.map((o) => (
            <label key={o.id} class="check choice">
              <input type="radio" name={`${grp}-style`} checked={led.style === o.id} onChange={() => set({ style: o.id })} />
              <span>{o.label}<span class="hint block">{o.hint}</span></span>
            </label>
          ))}
        </div>
        <p class="hint">Die Firmware des GoXLR kennt nur diese vier Stile. „Meter“ zeigt den Pegel, den das GoXLR selbst misst, nicht den aus Wave Link.</p>

        <div class="field-label" style={{ marginTop: '12px' }}>Modus</div>
        <div class="row">
          {MODES.map((o) => (
            <label key={o.id} class="check">
              <input type="radio" name={`${grp}-mode`} checked={led.mode === o.id} onChange={() => set({ mode: o.id })} />
              <span>{o.label}</span>
            </label>
          ))}
          {led.mode === 'relative' && (
            <label class="field" style={{ marginBottom: 0, marginLeft: '16px' }}>
              <span class="field-label">Quelle der Farbe</span>
              <select value={led.source} onChange={(e) => set({ source: (e.target as HTMLSelectElement).value as LedSource })}>
                <option value="position">Faderposition</option>
                <option value="level">Wave-Link-Pegel</option>
              </select>
            </label>
          )}
        </div>
        <p class="hint">
          {led.mode === 'static'
            ? 'Statisch: Ein fester Verlauf über die ganze Leiste (unten nach oben); die Position bestimmt nur, wie weit er leuchtet. Die Hardware kennt nur 2 Farben, daher wirken der erste und der letzte Stützpunkt.'
            : 'Relativ: Die Farbe hängt vom Wert ab und kann mehrere Stützpunkte haben. Die Hardware kennt nur 2 Farben: Die Bridge rechnet die Farbe aus dem Wert (auf Sechzehntel gerundet) und schreibt sie bei Änderung neu, höchstens etwa 8-mal pro Sekunde.'}
          {led.mode === 'relative' && led.source === 'level' ? ' Quelle Wave-Link-Pegel: Der echte Pegel wirkt als Farbe, die Balkenlänge bleibt die Faderposition.' : ''}
        </p>

        {styleIsMeter(led.style) && <MeterTuneEditor led={led} set={props.onChange} slot={props.testSlot} grp={grp} />}

        <h3 style={{ marginTop: '12px' }}>Stützpunkte</h3>
        <StopsEditor led={led} set={props.onChange} />
        <ErrorList lines={errors} title="Eingabe ungültig" />
      </fieldset>

      <h3 style={{ marginTop: '16px' }}>Vorlagen</h3>
      <Templates led={led} set={props.onChange} />

      <h3 style={{ marginTop: '16px' }}>Am Gerät testen</h3>
      <TestBox led={led} slot={props.testSlot} />
    </div>
  );
}

const FLOORS = [-72, -60, -48, -36, -24];

/** Ausschlag der Pegelanzeige: Empfindlichkeit, Anzeigebereich, Ansprechverhalten, mit Live-Vorschau. */
function MeterTuneEditor(props: { led: FaderLed; set: (l: FaderLed) => void; slot: number; grp: string }) {
  const s = useStore();
  const tune = meterOf(props.led);
  const put = (p: Partial<MeterTune>) => props.set({ ...props.led, meter: { ...tune, ...p } });
  const num = (e: Event) => Number((e.target as HTMLInputElement).value);
  const sl = s.snapshot?.slots[props.slot];
  const sim = s.snapshot?.levelsim;
  const pos = sl ? Math.min(1, Math.max(0, sl.fader / 255)) : 1;
  const fill = meterFill(sl?.meter, tune) * pos;
  const changed = JSON.stringify(tune) !== JSON.stringify(DEFAULT_METER);
  return (
    <div class="meter-tune" style={{ marginTop: '12px' }}>
      <h3>Ausschlag der Pegelanzeige</h3>
      <p class="hint">Gilt für die „Pegelanzeige über Ersatzsignal“. Die Sicherheitsgrenze des Ersatzsignals (-12 dBFS) bleibt; die Verstärkung wird davor begrenzt.</p>
      <div class="led-preview">
        <FaderLedBar led={props.led} value={fill} height={160} label={`Live-Vorschau Fader ${props.slot + 1}`} />
        <div class="led-preview-side">
          <label class="field">
            <span class="field-label">Empfindlichkeit: {tune.gain_db > 0 ? '+' : ''}{tune.gain_db} dB</span>
            <input type="range" min="-20" max="20" step="1" value={tune.gain_db} aria-label="Empfindlichkeit in dB" onInput={(e) => put({ gain_db: num(e) })} />
          </label>
          <label class="field">
            <span class="field-label">Anzeigebereich ab</span>
            <select value={String(tune.floor_db)} onChange={(e) => put({ floor_db: Number((e.target as HTMLSelectElement).value) })}>
              {(FLOORS.includes(tune.floor_db) ? FLOORS : [...FLOORS, tune.floor_db].sort((a, b) => a - b)).map((f) => <option key={f} value={String(f)}>{f} dB</option>)}
            </select>
          </label>
          <label class="field">
            <span class="field-label">Abfallzeit: {tune.release_ms === 0 ? 'sofort' : `${tune.release_ms} ms`}</span>
            <input type="range" min="0" max="2000" step="50" value={tune.release_ms} aria-label="Abfallzeit in ms" onInput={(e) => put({ release_ms: num(e) })} />
          </label>
          <label class="field">
            <span class="field-label">Spitzenhaltung: {tune.hold_ms === 0 ? 'aus' : `${tune.hold_ms} ms`}</span>
            <input type="range" min="0" max="2000" step="50" value={tune.hold_ms} aria-label="Spitzenhaltung in ms" onInput={(e) => put({ hold_ms: num(e) })} />
          </label>
          {changed && <button type="button" onClick={() => props.set({ ...props.led, meter: { ...DEFAULT_METER } })}>Auf Standard zurück</button>}
          <p class="hint">
            Empfindlichkeit: leise Quellen schlagen weiter aus. Anzeigebereich: alles unter der Grenze bleibt dunkel, damit die Leiste nicht schon bei Leisem halb voll ist. Anstieg immer sofort; Abfallzeit und Spitzenhaltung beruhigen die Anzeige.
            {' '}Vorschau: Wave-Link-Pegel von Fader {props.slot + 1} mit diesen Werten ({sim?.playing ? 'live' : 'Pegelanzeige über Ersatzsignal ist aus, nur Näherung'}; ohne Abfallzeit/Spitzenhaltung). Am Gerät mit „Am Gerät testen“ unten.
          </p>
        </div>
      </div>
    </div>
  );
}

