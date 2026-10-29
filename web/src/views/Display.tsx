import { useState } from 'preact/hooks';
import { api, errorLines, type ScribbleMode } from '../api';
import { LedEditor } from '../components/LedEditor';
import { LedGroupSection } from '../components/LedGroupSection';
import { ColorField, Field, Loading, PageHeader } from '../components/ui';
import { FaderLedBar } from '../components/FaderLedBar';
import { BUILTIN_TEMPLATES, applyTemplate, defaultLed, previewValue, styleIsMeter } from '../ledlogic';
import { edit, notify, useStore, working } from '../store';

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
      <LevelSimPanel />
      <DarkPanel />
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
              <label key={o.id} class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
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
      <section class="panel">
        <h2>Fader-LEDs: Standard</h2>
        <p class="hint">Gilt für alle Fader, die weder über Gruppe noch Slot eine eigene Darstellung haben.</p>
        <LedEditor idPrefix="std" led={cfg.display.fader_led ?? defaultLed()} onChange={(l) => edit((c) => { c.display.fader_led = l; })} testSlot={0} />
        <label class="check field" style={{ display: 'flex', flexDirection: 'row', marginTop: '16px' }}>
          <input type="checkbox" checked={!!cfg.display.fader_led_swap} onChange={(e) => edit((c) => { c.display.fader_led_swap = (e.target as HTMLInputElement).checked; })} />
          <span>Farben unten/oben vertauschen <span class="muted">(nur für Sonderfälle)</span></span>
        </label>
        <p class="hint">„Farbe unten“ liegt am Gerät unten (an Firmware 1.4.3 geprüft), die Vorschau zeigt dasselbe. Den Schalter nur verwenden, wenn ein Gerät es ausnahmsweise andersherum zeigt.</p>
      </section>
      <LedGroupSection />
    </>
  );
}

const SIM_CHANNELS = ['Game', 'Chat', 'Music', 'Sample'];

/** "Pegelanzeige über Ersatzsignal": Schalter, Erklärung, Status und Live-Vorschau. */
function LevelSimPanel() {
  const s = useStore();
  const cfg = working(s);
  if (!cfg) return null;
  const on = !!cfg.display.level_sim;
  const live = s.snapshot?.levelsim;
  const slots = s.snapshot?.slots ?? [];
  const meterStyle = styleIsMeter(cfg.display.fader_led?.style ?? 'gradient');
  const tpl = BUILTIN_TEMPLATES.find((t) => t.id === 'builtin-meter-gr');
  const solid = BUILTIN_TEMPLATES.find((t) => t.id === 'builtin-meter-solid');
  return (
    <section class="panel">
      <h2>Pegelanzeige über Ersatzsignal</h2>
      <label class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
        <input type="checkbox" checked={on} onChange={(e) => edit((c) => { c.display.level_sim = (e.target as HTMLInputElement).checked; })} />
        <span>Pegelanzeige über Ersatzsignal <span class="muted">(Standard: aus)</span></span>
      </label>
      <p class="hint">
        Die LED-Leisten springen mit dem Pegel wie beim Original-GoXLR. Dafür spielt die Bridge pro Fader einen leisen
        60-Hz-Ton auf die GoXLR-Kanäle {SIM_CHANNELS.join(', ')} (Fader 1 bis 4). Diese Kanäle sind im GoXLR nirgendwohin
        geroutet, der Ton ist also nicht zu hören. Seine Lautstärke folgt dem Wave-Link-Pegel dessen, was der Fader gerade
        steuert. Der GoXLR misst nach dem Fader: Fader runter ergibt einen kürzeren Balken.
      </p>
      <p class="hint">
        Sicherheitsregeln (laufend geprüft, bei Verstoß sofort Stille): Routing der vier Kanäle leer, keiner davon ist
        Windows-Standardgerät, kein anderes Programm spielt darauf, Signal begrenzt (höchstens etwa -14 dBFS).
        Die LED-Leiste braucht dafür einen Pegel-Stil (Vorlage „Aussteuerung“); der bisherige Modus
        „ganze Leiste nach Pegel einfärben“ bleibt wählbar.
      </p>
      {on && !meterStyle && (
        <p class="hint warn-text">Der Standard-Stil der Fader-LEDs ist kein Pegel-Stil. Ohne Pegel-Stil (Gruppe/Slot) bleibt der Ton für diesen Fader aus.</p>
      )}
      <div class="row" style={{ gap: '8px', flexWrap: 'wrap', marginTop: '8px' }}>
        {tpl && <button type="button" onClick={() => edit((c) => { c.display.fader_led = applyTemplate(tpl, c.display.fader_led); })}>Vorlage „Aussteuerung“ als Standard</button>}
        {solid && <button type="button" onClick={() => edit((c) => { c.display.fader_led = applyTemplate(solid, c.display.fader_led); })}>Einfarbig als Standard</button>}
      </div>
      {on && (
        <>
          <h3 style={{ marginTop: '16px' }}>Status</h3>
          {!live || !live.enabled ? (
            <p class="muted">Wird nach dem Speichern aktiv.</p>
          ) : live.playing ? (
            <p>Läuft.</p>
          ) : (
            <ul class="warn-list" aria-live="polite">
              {(live.problems.length ? live.problems : ['Angehalten']).map((p, i) => (<li key={i}><span class="lv warn">Angehalten</span><span class="m">{p}</span></li>))}
            </ul>
          )}
          <h3 style={{ marginTop: '16px' }}>Live-Vorschau</h3>
          <div class="row" style={{ gap: '24px', flexWrap: 'wrap' }}>
            {slots.map((sl) => (
              <div key={sl.index} style={{ textAlign: 'center' }}>
                {sl.led && <FaderLedBar state={sl.led} value={previewValue(sl.led.style, sl.fader, sl.meter, !!live?.playing, sl.sim_fill)} height={120} label={`Vorschau Fader ${sl.index + 1}`} />}
                <div class="muted" style={{ marginTop: '4px' }}>{sl.index + 1}: {SIM_CHANNELS[sl.index]}</div>
              </div>
            ))}
          </div>
          <p class="hint">Vorschau aus den Wave-Link-Pegeln (Näherung); maßgeblich ist, was der GoXLR zeigt.</p>
        </>
      )}
    </section>
  );
}

/** GoXLR dunkel bei Standby/Herunterfahren (und optional Sperre/Bildschirm aus), mit Test. */
function DarkPanel() {
  const s = useStore();
  const cfg = working(s);
  const [busy, setBusy] = useState(false);
  if (!cfg) return null;
  const sleep = cfg.display.dark_on_sleep ?? true;
  const lock = cfg.display.dark_on_lock ?? false;
  const faders = cfg.display.dark_faders_down ?? true;
  const local = s.session?.local !== false;
  async function test() {
    setBusy(true);
    try {
      await api.powerSimulate('suspend');
      notify('GoXLR für 5 Sekunden dunkel (Test, kein echter Standby)');
      await new Promise((r) => setTimeout(r, 5000));
      await api.powerSimulate('resume');
      notify('Anzeige wiederhergestellt');
    } catch (e) {
      notify(errorLines(e)[0] ?? 'Fehler');
    }
    setBusy(false);
  }
  return (
    <section class="panel">
      <h2>GoXLR dunkel, wenn der PC schläft</h2>
      <label class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
        <input type="checkbox" checked={sleep} onChange={(e) => edit((c) => { c.display.dark_on_sleep = (e.target as HTMLInputElement).checked; })} />
        <span>Bei Standby, Ruhezustand, Herunterfahren, Neustart und Abmelden abdunkeln</span>
      </label>
      <label class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
        <input type="checkbox" checked={lock} onChange={(e) => edit((c) => { c.display.dark_on_lock = (e.target as HTMLInputElement).checked; })} />
        <span>Auch bei Bildschirmsperre und wenn der Bildschirm ausgeht</span>
      </label>
      <label class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
        <input type="checkbox" checked={faders} onChange={(e) => edit((c) => { c.display.dark_faders_down = (e.target as HTMLInputElement).checked; })} />
        <span>Fader dabei auf 0 fahren (beim Aufwachen zurück)</span>
      </label>
      <p class="hint">Vorher gehen alle Tasten-LEDs, Fader-Leisten und Scribbles aus und das Ersatzsignal der Pegelanzeige stoppt. Beim Aufwachen bzw. Entsperren prüft die Bridge den GoXLR, schreibt Konfiguration und Anzeige neu und verbindet Wave Link neu. Im Log steht jeweils, wie lange das Abdunkeln gedauert hat.</p>
      {local && <button type="button" disabled={busy} onClick={() => void test()}>Testen: 5 Sekunden dunkel</button>}
    </section>
  );
}

