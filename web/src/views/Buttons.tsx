import { useState } from 'preact/hooks';
import { api, errorLines, type Action } from '../api';
import { ActionForm } from '../components/ActionForm';
import { Loading, PageHeader, actionSummary } from '../components/ui';
import { edit, notify, useStore, working } from '../store';
import { micMuteTemplate } from '../targets';

interface Item {
  name: string;
  label: string;
  title: string;
  x: number;
  y: number;
  w: number;
  h: number;
  round?: boolean;
}

const items: Item[] = [];
const labels: { text: string; x: number; y: number }[] = [];
const tracks: { x: number }[] = [];
const rect = (name: string, label: string, title: string, x: number, y: number, w: number, h: number) =>
  items.push({ name, label, title, x, y, w, h });

for (let i = 0; i < 4; i++) {
  const cx = 56 + i * 80;
  tracks.push({ x: cx - 10 });
  labels.push({ text: `Fader ${i + 1}`, x: cx, y: 22 });
  rect(`Fader${i + 1}Mute`, `Mute ${i + 1}`, `Fader ${i + 1}: Mute-Taste`, cx - 28, 204, 56, 30);
}
rect('MicrophoneMute', 'Cough', 'Cough (Mikrofon stumm)', 28, 270, 124, 32);
rect('Bleep', 'Bleep', 'Bleep', 168, 270, 124, 32);
labels.push({ text: 'Effekt', x: 410, y: 132 });
for (let i = 0; i < 6; i++) rect(`EffectSelect${i + 1}`, String(i + 1), `Effekt-Taste ${i + 1}`, 400 + i * 56, 142, 48, 30);
for (const [i, [n, l]] of ([['EffectFx', 'Fx'], ['EffectMegaphone', 'Megaphone'], ['EffectRobot', 'Robot'], ['EffectHardTune', 'HardTune']] as const).entries())
  rect(n, l, `Effekt ${l}`, 400 + i * 84, 182, 78, 30);
labels.push({ text: 'Sampler', x: 410, y: 252 });
for (const [i, l] of (['A', 'B', 'C'] as const).entries()) rect(`SamplerSelect${l}`, l, `Sampler-Bank ${l}`, 400 + i * 56, 262, 48, 30);
const pads = [['SamplerTopLeft', 'Oben links'], ['SamplerTopRight', 'Oben rechts'], ['SamplerBottomLeft', 'Unten links'], ['SamplerBottomRight', 'Unten rechts']] as const;
pads.forEach(([n, l], i) => rect(n, l, `Sampler-Pad ${l}`, 400 + (i % 2) * 88, 306 + Math.floor(i / 2) * 40, 80, 32));
rect('SamplerClear', 'Clear', 'Sampler Clear', 588, 306, 80, 32);

const ENCODERS = ['Pitch', 'Gender', 'Reverb', 'Echo'];
const encX = (i: number) => 424 + i * 84;

type Sel = { kind: 'button'; name: string } | { kind: 'encoder'; name: string };

export function ButtonsView() {
  const s = useStore();
  const cfg = working(s);
  const [sel, setSel] = useState<Sel>({ kind: 'button', name: 'Fader1Mute' });
  if (!cfg) return (<><PageHeader title="Tasten & Encoder" /><Loading /></>);

  const pressed = new Set(s.snapshot?.buttons_pressed ?? []);
  const lbl = new Map(s.actions.map((a) => [a.type, a.label]));
  const noop: Action = { type: 'noop' };
  const act = (n: string) => cfg.buttons[n];
  const assigned = (n: string) => !!act(n) && act(n)!.type !== 'noop';
  const activate = (e: KeyboardEvent, f: () => void) => {
    if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); f(); }
  };

  const savedBtn = s.config?.buttons[sel.name];
  const savedEnc = s.config?.encoders[sel.name];

  async function run(a: Action) {
    try { await api.postAction(a); notify('Aktion ausgeführt'); } catch (e) { notify(errorLines(e)[0] ?? 'Fehler'); }
  }

  return (
    <>
      <PageHeader title="Tasten & Encoder" />
      <div class="grid" style={{ gridTemplateColumns: 'minmax(0, 1.6fr) minmax(280px, 1fr)', alignItems: 'start' }}>
        <section class="panel">
          <svg class="device-svg" viewBox="0 0 740 390" role="group" aria-label="GoXLR-Schema. Taste auswählen, um die Aktion zu bearbeiten.">
            {labels.map((l) => <text key={l.text} class="dv-label" x={l.x} y={l.y} style={{ textAnchor: l.x > 380 ? 'start' : 'middle' }}>{l.text}</text>)}
            {tracks.map((t) => <rect key={t.x} class="dv-track" x={t.x} y={32} width={20} height={160} rx={4} />)}
            {items.map((it) => {
              const isSel = sel.kind === 'button' && sel.name === it.name;
              const pick = () => setSel({ kind: 'button', name: it.name });
              return (
                <g
                  key={it.name}
                  class={`dv-btn${assigned(it.name) ? ' assigned' : ''}${pressed.has(it.name) ? ' pressed' : ''}${isSel ? ' selected' : ''}`}
                  role="button" tabIndex={0} aria-pressed={isSel}
                  aria-label={`${it.title}: ${actionSummary(act(it.name), lbl)}`}
                  onClick={pick} onKeyDown={(e) => activate(e, pick)}
                >
                  <title>{it.title}</title>
                  <rect x={it.x} y={it.y} width={it.w} height={it.h} rx={4} />
                  <text x={it.x + it.w / 2} y={it.y + it.h / 2 + 4}>{it.label}</text>
                </g>
              );
            })}
            <text class="dv-label" x={410} y={26} style={{ textAnchor: 'start' }}>Encoder</text>
            {ENCODERS.map((n, i) => {
              const isSel = sel.kind === 'encoder' && sel.name === n;
              const e = cfg.encoders[n];
              const has = !!e && (e.cw.type !== 'noop' || e.ccw.type !== 'noop');
              const pick = () => setSel({ kind: 'encoder', name: n });
              return (
                <g
                  key={n}
                  class={`dv-btn${has ? ' assigned' : ''}${isSel ? ' selected' : ''}`}
                  role="button" tabIndex={0} aria-pressed={isSel}
                  aria-label={`Encoder ${n}`}
                  onClick={pick} onKeyDown={(ev) => activate(ev, pick)}
                >
                  <title>{`Encoder ${n}`}</title>
                  <circle cx={encX(i)} cy={70} r={30} />
                  <text x={encX(i)} y={74}>{n}</text>
                </g>
              );
            })}
          </svg>
          <p class="hint">Hervorgehobene Tasten sind belegt; ausgefüllte Tasten sind gerade am Gerät gedrückt.</p>
        </section>

        <section class="panel">
          {sel.kind === 'button' ? (
            <>
              <h2>{items.find((i) => i.name === sel.name)?.title ?? sel.name}</h2>
              <p class="muted">
                Gespeichert: {savedBtn ? actionSummary(savedBtn, lbl) : 'keine Belegung in der Konfiguration (Standard: keine Aktion)'}
              </p>
              {sel.name === 'MicrophoneMute' && <MicTemplate onPick={(a) => edit((c) => { c.buttons[sel.name] = a; })} />}
              <ActionForm value={act(sel.name) ?? noop} actions={s.actions} groups={cfg.groups} onChange={(a) => edit((c) => { c.buttons[sel.name] = a; })} />
              <div class="row">
                <button type="button" onClick={() => void run(act(sel.name) ?? noop)} disabled={!act(sel.name) || act(sel.name)!.type === 'noop'}>Jetzt ausführen</button>
                <button type="button" onClick={() => edit((c) => { if (savedBtn) c.buttons[sel.name] = structuredClone(savedBtn); else delete c.buttons[sel.name]; })}>Auf gespeicherten Stand</button>
              </div>
            </>
          ) : (
            <>
              <h2>Encoder {sel.name}</h2>
              <p class="muted">
                Gespeichert: rechts {actionSummary(savedEnc?.cw, lbl)}, links {actionSummary(savedEnc?.ccw, lbl)}
              </p>
              {(['cw', 'ccw'] as const).map((dir) => (
                <ActionForm
                  key={dir}
                  label={dir === 'cw' ? 'Rechts drehen (cw)' : 'Links drehen (ccw)'}
                  value={cfg.encoders[sel.name]?.[dir] ?? noop}
                  actions={s.actions}
                  groups={cfg.groups}
                  onChange={(a) => edit((c) => { const e = c.encoders[sel.name] ?? { cw: { ...noop }, ccw: { ...noop } }; e[dir] = a; c.encoders[sel.name] = e; })}
                />
              ))}
              <div class="row">
                <button type="button" onClick={() => edit((c) => { if (savedEnc) c.encoders[sel.name] = structuredClone(savedEnc); else delete c.encoders[sel.name]; })}>Auf gespeicherten Stand</button>
              </div>
            </>
          )}
        </section>
      </div>
    </>
  );
}

/** Vorlage „Mikrofon stumm (GoXLR-Verhalten)“ für die Cough-Taste, Ziel wählbar. */
function MicTemplate(props: { onPick: (a: Action) => void }) {
  const s = useStore();
  const cfg = working(s);
  const [mix, setMix] = useState('');
  const [mode, setMode] = useState<'hold' | 'toggle'>('hold');
  const mic = cfg?.monitoring.mic_channel ?? '';
  const mixes = s.snapshot?.matrix.mixes ?? [];
  return (
    <div class="panel-sub" style={{ marginBottom: '12px' }}>
      <h3>Vorlage: Mikrofon stumm (GoXLR-Verhalten)</h3>
      <p class="hint">Halten: stumm, solange die Taste gedrückt ist. Umschalten: kurz drücken schaltet beim Loslassen um, 0,5 s halten macht überall stumm (LED blinkt), der nächste kurze Druck hebt alles auf. Rot = stumm, Orange = teilweise stumm. Im Modus Direct wird bei „überall“ auch das Direkt-Signal stumm.</p>
      <div class="row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <select value={mode} onChange={(e) => setMode((e.target as HTMLSelectElement).value as 'hold' | 'toggle')} aria-label="Verhalten">
          <option value="hold">Halten</option>
          <option value="toggle">Umschalten</option>
        </select>
        <select value={mix} onChange={(e) => setMix((e.target as HTMLSelectElement).value)} aria-label="Mute-Ziel">
          <option value="">Überall (Kanal {mic || '?'})</option>
          {mixes.map((x) => <option key={x.id} value={x.name}>Nur {x.name}</option>)}
        </select>
        <button type="button" disabled={!mic} onClick={() => props.onPick(micMuteTemplate(mic, mix || undefined, mode))}>Übernehmen</button>
      </div>
      {!mic && <p class="hint">Zuerst auf der Seite Gerät den Mikrofon-Kanal in Wave Link wählen.</p>}
    </div>
  );
}

