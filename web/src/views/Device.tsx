import { useState } from 'preact/hooks';
import { useEffect } from 'preact/hooks';
import { api, errorLines, type Belegung, type Config, type InputIo, type MicType } from '../api';
import { confirmDialog } from '../components/Dialog';
import { ErrorList, Field, Loading, PageHeader } from '../components/ui';
import { GAIN_JUMP_DB, IO_JUMP, ioLevel, monitorVolume } from '../logic';
import { edit, notify, useStore, working } from '../store';

export const IN_LABEL: Record<string, string> = {
  mic: 'Mikrofon', line_in: 'Line In', console: 'Konsole', system: 'System', game: 'Spiel', chat: 'Chat', music: 'Musik', sample: 'Sampler',
};
export const OUT_LABEL: Record<string, string> = {
  headphones: 'Kopfhörer', broadcast: 'Stream-Mix', chat_mic: 'Chat-Mikrofon', sampler: 'Sampler', line_out: 'Line Out',
};
const MIC_LABEL: Record<MicType, string> = { dynamic: 'Dynamisch', condenser: 'Kondensator', jack: 'Klinke' };

export function DeviceView() {
  const s = useStore();
  const cfg = working(s);
  const [busy, setBusy] = useState(false);
  const [applyErr, setApplyErr] = useState<string[]>([]);
  const [modeBusy, setModeBusy] = useState(false);
  const [modeErr, setModeErr] = useState<string[]>([]);
  if (!cfg) return (<><PageHeader title="Gerät" /><Loading /></>);

  const saved = s.config!;
  const gain = cfg.device.mic.gain;
  const gainDelta = gain - saved.device.mic.gain;
  const hp = cfg.device.volumes['headphones'] ?? 0;
  const hpRaised = hp > (saved.device.volumes['headphones'] ?? 0);

  const setGain = (v: number) => edit((c) => { c.device.mic.gain = Math.min(72, Math.max(0, Math.round(v))); });
  const mon = cfg.monitoring;
  const live = s.snapshot?.monitoring;
  const active = live?.mode ?? saved.monitoring.mode;
  const setMon = (f: (m: Config['monitoring']) => void) => edit((c) => { f(c.monitoring); });
  const channels = (s.snapshot?.matrix.channels ?? []).filter((c) => c.type === 'Hardware' || /mic/i.test(c.name));
  const mixes = s.snapshot?.matrix.mixes ?? [];
  async function switchMode(mode: 'direct' | 'wavelink') {
    setModeBusy(true);
    setModeErr([]);
    try { await api.postAction({ type: 'monitoring.mode', mode } as never); } catch (e) { setModeErr(errorLines(e)); }
    setModeBusy(false);
  }
  const previewVol = monitorVolume(mon.curve, mon.trim_db, live?.level ?? 1);
  const setHp = (v: number) => edit((c) => { c.device.volumes['headphones'] = Math.min(255, Math.max(0, Math.round(v))); });

  async function reapply() {
    const ok = await confirmDialog({
      title: 'Konfiguration neu auf das Gerät schreiben?',
      body: 'Mikrofon, Routing und Pegel werden aus der gespeicherten Konfiguration erneut gesetzt. Dabei können kurz Pegel springen.',
      confirmLabel: 'Neu schreiben',
    });
    if (!ok) return;
    setBusy(true);
    setApplyErr([]);
    try { await api.deviceApply(); notify('Konfiguration auf das Gerät geschrieben'); } catch (e) { setApplyErr(errorLines(e)); }
    setBusy(false);
  }

  return (
    <>
      <PageHeader title="Gerät">
        <button type="button" onClick={() => void reapply()} disabled={busy}>Neu auf Gerät schreiben</button>
      </PageHeader>
      <ErrorList lines={applyErr} title="Schreiben fehlgeschlagen" />
      <p class="hint">Änderungen werden als Entwurf gesammelt und mit „Speichern“ auf das Gerät angewendet. „Neu schreiben“ verwendet den gespeicherten Stand.</p>
      <div class="grid grid-2">
        <section class="panel">
          <h2>Mikrofon</h2>
          <Field label="Typ">
            <select value={cfg.device.mic.type} onChange={(e) => edit((c) => { c.device.mic.type = (e.target as HTMLSelectElement).value as MicType; })}>
              {(Object.keys(MIC_LABEL) as MicType[]).map((t) => <option key={t} value={t}>{MIC_LABEL[t]}</option>)}
            </select>
          </Field>
          <Field label="Gain (0 bis 72 dB)">
            <div class="row">
              <input type="range" min="0" max="72" step="1" value={gain} style={{ flex: 1 }} aria-label="Gain Regler" onInput={(e) => setGain(Number((e.target as HTMLInputElement).value))} />
              <input type="number" min="0" max="72" step="1" value={gain} style={{ width: '72px' }} aria-label="Gain Wert" onInput={(e) => setGain(Number((e.target as HTMLInputElement).value))} />
            </div>
          </Field>
          {gainDelta > GAIN_JUMP_DB && (
            <div class="alert alert-warn" role="alert">
              Gain steigt um {gainDelta} dB gegenüber dem gespeicherten Wert. Das kann zu einem lauten Pegelsprung führen. Beim Speichern ist eine Bestätigung nötig.
            </div>
          )}
        </section>
        <section class="panel">
          <h2>Kopfhörer</h2>
          <Field label="Pegel (0 bis 255)">
            <div class="row">
              <input type="range" min="0" max="255" step="1" value={hp} style={{ flex: 1 }} aria-label="Kopfhörerpegel Regler" onInput={(e) => setHp(Number((e.target as HTMLInputElement).value))} />
              <input type="number" min="0" max="255" step="1" value={hp} style={{ width: '72px' }} aria-label="Kopfhörerpegel Wert" onInput={(e) => setHp(Number((e.target as HTMLInputElement).value))} />
            </div>
          </Field>
          {hpRaised && (
            <div class="alert alert-warn" role="alert">
              Der Kopfhörerpegel wird erhöht. Beim Speichern ist eine Bestätigung nötig.
            </div>
          )}
        </section>
      </div>
      <section class="panel">
        <h2>Monitoring</h2>
        <p class="hint">So hörst du dich im Kopfhörer. Wave Link bleibt die Einstellstelle: Der Regler des Mikrofons im Monitor-Mix gilt in beiden Modi.</p>
        <ErrorList lines={modeErr} title="Umschalten fehlgeschlagen" />
        <div class="row" role="group" aria-label="Monitoring-Modus">
          <button type="button" aria-pressed={active === 'wavelink'} class={active === 'wavelink' ? 'primary' : ''} disabled={modeBusy} onClick={() => void switchMode('wavelink')}>Wave Link</button>
          <button type="button" aria-pressed={active === 'direct'} class={active === 'direct' ? 'primary' : ''} disabled={modeBusy} onClick={() => void switchMode('direct')}>Direct (über das GoXLR)</button>
        </div>
        <p class="hint">Wave Link: Das Mikrofon läuft über Wave Link in den Monitor-Mix (mehr Latenz). Direct: Das GoXLR legt das Mikrofon direkt auf den Kopfhörer (minimale Latenz); die Bridge stellt das Mikrofon im Monitor-Mix stumm, damit du dich nicht doppelt hörst.
          Der Modus wird gespeichert und nach einem Neustart oder GoXLR-Reset wieder gesetzt.</p>
        <div class="grid grid-2">
          <Field label="Mikrofon-Kanal in Wave Link">
            <select value={mon.mic_channel} onChange={(e) => setMon((m) => { m.mic_channel = (e.target as HTMLSelectElement).value; })}>
              <option value="">Nicht eingerichtet</option>
              {!channels.some((c) => c.name === mon.mic_channel) && mon.mic_channel && <option value={mon.mic_channel}>{mon.mic_channel} (nicht gefunden)</option>}
              {channels.map((c) => <option key={c.id} value={c.name}>{c.name}</option>)}
            </select>
          </Field>
          <Field label="Monitor-Mix in Wave Link">
            <select value={mon.monitor_mix} onChange={(e) => setMon((m) => { m.monitor_mix = (e.target as HTMLSelectElement).value; })}>
              <option value="">Nicht eingerichtet</option>
              {!mixes.some((x) => x.name === mon.monitor_mix) && mon.monitor_mix && <option value={mon.monitor_mix}>{mon.monitor_mix} (nicht gefunden)</option>}
              {mixes.map((x) => <option key={x.id} value={x.name}>{x.name}</option>)}
            </select>
          </Field>
        </div>
        <Field label="Trim des Direkt-Signals (-24 bis +24 dB)">
          <div class="row">
            <input type="range" min="-24" max="24" step="0.5" value={mon.trim_db} style={{ flex: 1 }} aria-label="Trim Regler" onInput={(e) => setMon((m) => { m.trim_db = Number((e.target as HTMLInputElement).value); })} />
            <input type="number" min="-24" max="24" step="0.5" value={mon.trim_db} style={{ width: '72px' }} aria-label="Trim Wert" onInput={(e) => setMon((m) => { m.trim_db = Math.min(24, Math.max(-24, Number((e.target as HTMLInputElement).value) || 0)); })} />
          </div>
        </Field>
        <Field label="Kurve (Wave-Link-Pegel zu Mic Monitor)">
          <div class="row">
            <select value={mon.curve.type === 'log' ? 'log' : 'linear'} onChange={(e) => setMon((m) => { m.curve = (e.target as HTMLSelectElement).value === 'log' ? { type: 'log', k: 2 } : { type: 'linear' }; })}>
              <option value="linear">Linear</option>
              <option value="log">Logarithmisch</option>
            </select>
            {mon.curve.type === 'log' && (
              <input type="number" min="0.5" max="8" step="0.5" value={mon.curve.k} style={{ width: '72px' }} aria-label="Kurvenstärke" onInput={(e) => setMon((m) => { m.curve = { type: 'log', k: Math.min(8, Math.max(0.5, Number((e.target as HTMLInputElement).value) || 2)) }; })} />
            )}
          </div>
        </Field>
        <p class="hint">Trim und Kurve gleichen die Lautstärke der beiden Modi an: Stelle im Modus Direct den Regler im Monitor-Mix auf einen mittleren Wert und ändere den Trim, bis es genauso laut klingt wie in Wave Link. Bei Pegel 100 % und Trim 0 dB steht Mic Monitor auf {monitorVolume(mon.curve, 0, 1)} von 255.</p>
        <label class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
          <input type="checkbox" checked={mon.device_mute_on_all ?? false} onChange={(e) => setMon((m) => { m.device_mute_on_all = (e.target as HTMLInputElement).checked; })} />
          <span>Bei „überall stumm“ auch am GoXLR stummschalten</span>
        </label>
        <p class="hint">Solange das Mikrofon in Wave Link überall stumm ist (Kanal „{mon.mic_channel || '?'}“ oder der Kanal der Cough-Taste), ist auch der Mic-Kanal am GoXLR stumm. Dann hören dich auch Programme nicht, die direkt „Chat Mic“ aufnehmen. Du hörst dich in dieser Zeit auch im Modus Direct nicht, selbst wenn eine Taste das Direkt-Signal sonst nicht mitschaltet.</p>
        <h3>Status</h3>
        <dl class="kv">
          <dt>Aktiver Modus</dt><dd>{active === 'direct' ? 'Direct (über das GoXLR)' : 'Wave Link'}</dd>
          <dt>Kanal und Mix in Wave Link</dt><dd>{live ? (live.resolved ? 'gefunden' : 'nicht gefunden') : '-'}</dd>
          <dt>Mikrofon im Monitor-Mix</dt><dd>{live ? (live.cell_present ? `Pegel ${live.level === null ? '-' : Math.round(live.level * 100) + ' %'}` : 'keine Zelle (nichts zu stummschalten, voller Pegel)') : '-'}</dd>
          <dt>Mic Monitor am GoXLR</dt><dd>{active === 'direct' ? `${live?.volume ?? 0} von 255 (Vorschau mit Entwurf: ${previewVol})` : 'aus'}</dd>
          <dt>Dein Mute (Direkt-Signal)</dt><dd>{active === 'direct' ? (live?.user_mute ? 'stumm' : 'hörbar') : '-'}</dd>
          <dt>Mic-Kanal am GoXLR</dt><dd>{live?.device_muted ? 'stumm' : 'frei'}</dd>
        </dl>
        {active === 'direct' && <div class="alert alert-info" role="note">Im Modus Direct ist das Mikrofon im Monitor-Mix absichtlich stumm gesetzt. Ein Mute, den du in Wave Link, am GoXLR (Slot-Mute) oder am Stream Deck setzt, wirkt auf das Direkt-Signal.</div>}
      </section>
      <IoSection />
      <BelegungSection />    </>
  );
}

/** Wave-Link-Kanal, über den ein Hardware-Eingang am PC ankommt, ist im Monitor-Mix hörbar. */
function heardInWaveLink(s: ReturnType<typeof useStore>, namePart: RegExp): boolean {
  const snap = s.snapshot;
  if (!snap) return false;
  const mix = snap.matrix.mixes.find((m) => m.name === snap.monitoring.monitor_mix);
  if (!mix) return false;
  return snap.matrix.channels.some((c) => namePart.test(c.name) && c.mixes.some((x) => x.id === mix.id && !x.muted && x.level > 0));
}

function Level({ label, value, saved, disabled, onChange }: { label: string; value: number; saved: number; disabled?: boolean; onChange: (v: number) => void }) {
  const set = (v: number) => onChange(Math.min(255, Math.max(0, Math.round(v))));
  return (
    <>
      <Field label={`${label} (0 bis 255)`}>
        <div class="row">
          <input type="range" min="0" max="255" step="1" value={value} disabled={disabled} style={{ flex: 1 }} aria-label={`${label} Regler`} onInput={(e) => set(Number((e.target as HTMLInputElement).value))} />
          <input type="number" min="0" max="255" step="1" value={value} disabled={disabled} style={{ width: '72px' }} aria-label={`${label} Wert`} onInput={(e) => set(Number((e.target as HTMLInputElement).value))} />
        </div>
      </Field>
      {!disabled && value - saved > IO_JUMP && (
        <div class="alert alert-warn" role="alert">{label} steigt von {saved} auf {value}. Beim Speichern ist eine Bestätigung nötig.</div>
      )}
    </>
  );
}

function InputPanel({ k, title, target, wlName }: { k: 'line_in' | 'console'; title: string; target: string; wlName: RegExp }) {
  const s = useStore();
  const cfg = working(s)!;
  const saved = s.config!;
  const io: InputIo = cfg.device.io[k];
  const set = (f: (x: InputIo) => void) => edit((c) => { f(c.device.io[k]); });
  const doubled = io.enabled && io.monitor && heardInWaveLink(s, wlName);
  return (
    <section class="panel">
      <h2>{title}</h2>
      <label class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
        <input type="checkbox" checked={io.enabled} onChange={(e) => set((x) => { x.enabled = (e.target as HTMLInputElement).checked; })} />
        <span>Ein <span class="muted">(kommt am PC als „{target}“ an, eigener Eingang in Wave Link)</span></span>
      </label>
      <Level label="Pegel" value={io.volume} saved={ioLevel(saved, k)} disabled={!io.enabled} onChange={(v) => set((x) => { x.volume = v; })} />
      <label class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
        <input type="checkbox" checked={io.monitor} disabled={!io.enabled} onChange={(e) => set((x) => { x.monitor = (e.target as HTMLInputElement).checked; })} />
        <span>Direkt abhören <span class="muted">(auf dem Kopfhörer, minimale Latenz)</span></span>
      </label>
      {doubled && (
        <div class="alert alert-warn" role="alert">„{target}“ ist auch in Wave Link im Monitor-Mix hörbar: Du hörst {title} dann doppelt. In Wave Link im Monitor-Mix stummschalten oder hier „Direkt abhören“ aus.</div>
      )}
    </section>
  );
}

function IoSection() {
  const s = useStore();
  const cfg = working(s);
  if (!cfg) return null;
  const saved = s.config!;
  const lo = cfg.device.io.line_out;
  const setLo = (f: (x: Config['device']['io']['line_out']) => void) => edit((c) => { f(c.device.io.line_out); });
  return (
    <>
      <div class="grid grid-2">
        <InputPanel k="line_in" title="Line In" target="Broadcast Stream Mix" wlName={/broadcast/i} />
        <InputPanel k="console" title="Console (optisch)" target="Sampler" wlName={/sampl/i} />
      </div>
      <section class="panel">
        <h2>Line Out</h2>
        <Field label="Betrieb">
          <select value={lo.mode} onChange={(e) => setLo((x) => { x.mode = (e.target as HTMLSelectElement).value as 'off' | 'headphones'; })}>
            <option value="off">Aus</option>
            <option value="headphones">Kopie des Kopfhörers (zweiter Kopfhörer, Boxen)</option>
          </select>
        </Field>
        <Level label="Pegel Line Out" value={lo.volume} saved={ioLevel(saved, 'line_out')} disabled={lo.mode === 'off'} onChange={(v) => setLo((x) => { x.volume = v; })} />
        <label class="check field" style={{ display: 'flex', flexDirection: 'row' }}>
          <input type="checkbox" checked={lo.mic_monitor} disabled={lo.mode === 'off'} onChange={(e) => setLo((x) => { x.mic_monitor = (e.target as HTMLInputElement).checked; })} />
          <span>Direct Monitoring des Mikrofons auch auf Line Out <span class="muted">(nur im Modus Direct)</span></span>
        </label>
        <p class="hint">Weitere Ausgänge mit eigenen Mixen laufen über andere Geräte am PC, die direkt in Wave Link eingebunden sind. Der GoXLR bekommt keinen zusätzlichen Wave-Link-Mix.</p>
      </section>
    </>
  );
}

function BelegungSection() {
  const s = useStore();
  const [b, setB] = useState<Belegung | null>(null);
  const [err, setErr] = useState<string[]>([]);
  const stamp = JSON.stringify(s.config?.device ?? null) + String(s.config?.display.level_sim) + (s.snapshot?.monitoring.mode ?? '');
  useEffect(() => {
    api.belegung().then((x) => { setB(x); setErr([]); }).catch((e) => setErr(errorLines(e)));
  }, [stamp]);
  return (
    <section class="panel">
      <h2>Belegung</h2>
      <p class="hint">Fest vorgegeben: welches GoXLR-Gerät und welcher Kanal wofür genutzt wird. Die Bridge prüft das beim Laden der Konfiguration und lehnt Abweichungen ab. Vom PC kommt nichts auf Chat Mic, Broadcast oder Sampler (Rückkopplung); Line In und Console sind Hardware-Eingänge und dürfen dorthin. Zeigt den gespeicherten Stand.</p>
      <ErrorList lines={err} title="Belegung nicht lesbar" />
      {b && (
        <div style={{ overflowX: 'auto' }}>
          <table>
            <thead><tr><th scope="col">Gerät</th><th scope="col">Kanal</th><th scope="col">Richtung</th><th scope="col">Verwendung</th><th scope="col">Aktiv</th></tr></thead>
            <tbody>
              {b.rows.map((r) => (
                <tr key={r.channel}>
                  <td>{r.device}</td>
                  <td>{IN_LABEL[r.channel] ?? OUT_LABEL[r.channel] ?? r.channel}</td>
                  <td>{r.direction}</td>
                  <td>{r.usage}</td>
                  <td>{r.active ? 'ja' : 'nein'}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p class="hint" style={{ marginTop: '8px' }}>Routing am Gerät: {Object.entries(b.routing).filter(([, o]) => o.length).map(([i, o]) => `${IN_LABEL[i] ?? i} → ${o.map((x) => OUT_LABEL[x] ?? x).join(', ')}`).join('; ')}</p>
        </div>
      )}
    </section>
  );
}