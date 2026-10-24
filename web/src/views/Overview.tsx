import { useState } from 'preact/hooks';
import { api, errorLines, type Conn, type LogEntry, type MonitorMode, type MonitoringState, type SlotState } from '../api';
import { FaderLedBar } from '../components/FaderLedBar';
import { Meter, PageHeader, Status } from '../components/ui';
import { previewValue } from '../ledlogic';
import { notify, useStore, working, writable } from '../store';

function FaderCard({ slot, sim }: { slot: SlotState; sim: boolean }) {
  const empty = slot.target === null;
  const pct = Math.round((slot.fader / 255) * 100);
  const levelPct = slot.level === null ? null : Math.round(slot.level * 100);
  return (
    <div class={`fader${slot.muted ? ' muted' : ''}${empty ? ' empty' : ''}`} style={{ '--swatch': slot.color ?? undefined } as never}>
      <div class="fader-name" title={slot.name ?? ''}>{empty ? `Slot ${slot.index + 1} (leer)` : slot.name ?? `Slot ${slot.index + 1}`}</div>
      <div class="fader-body">
        {slot.led && <FaderLedBar state={slot.led} value={previewValue(slot.led.style, slot.fader, slot.meter, sim, slot.sim_fill)} label={`LED-Leiste Fader ${slot.index + 1}`} />}
        <div class="fader-track" role="meter" aria-label={`Fader ${slot.index + 1}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
          <div class="fader-fill" style={{ height: `${pct}%` }} />
        </div>
      </div>
      <div class="fader-value" title="Pegel in Wave Link">{levelPct === null ? '–' : `${levelPct} %`}</div>
      <div class="muted mono">Fader {pct} % ({slot.fader})</div>
      <div class="tags">
        {slot.muted && <span class="tag mute">Stumm</span>}
        {slot.touched && <span class="tag on">Berührt</span>}
      </div>
    </div>
  );
}

const MODES: { id: MonitorMode; label: string }[] = [
  { id: 'wavelink', label: 'Wave Link' },
  { id: 'direct', label: 'Direct' },
];

function MonitoringPanel({ mon, wavelink, canWrite }: { mon: MonitoringState | undefined; wavelink: Conn; canWrite: boolean }) {
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string[]>([]);

  async function setMode(mode: MonitorMode) {
    setBusy(true);
    setErr([]);
    try {
      await api.postAction({ type: 'monitoring.mode', mode });
    } catch (e) {
      setErr(errorLines(e));
    } finally {
      setBusy(false);
    }
  }

  if (!mon) {
    return (
      <section class="panel">
        <h2>Monitoring</h2>
        <p class="muted">Keine Monitoring-Daten von der Bridge.</p>
      </section>
    );
  }
  const unset = !mon.mic_channel || !mon.monitor_mix;
  const offline = wavelink !== 'connected';
  return (
    <section class="panel">
      <h2>Monitoring</h2>
      <div class="row" role="group" aria-label="Monitoring-Modus">
        {MODES.map((m) => (
          <button key={m.id} type="button" class={mon.mode === m.id ? 'primary' : undefined} aria-pressed={mon.mode === m.id} disabled={busy || unset || !canWrite} onClick={() => mon.mode !== m.id && void setMode(m.id)}>
            {m.label}
          </button>
        ))}
        <span class="muted">Aktuell: {mon.mode === 'direct' ? 'Direct (GoXLR direkt auf Kopfhörer)' : 'Wave Link'}</span>
      </div>
      {err.length > 0 && <div class="alert alert-error" role="alert" style={{ marginTop: '8px', marginBottom: 0 }}>{err[0]}</div>}
      {unset ? (
        <p class="hint" style={{ marginTop: '8px' }}>
          Nicht eingerichtet: Mikrofon-Kanal oder Monitor-Mix fehlt. <a href="#/geraet">Auf der Seite Gerät einrichten</a>.
        </p>
      ) : (
        <dl class="kv" style={{ marginTop: '12px' }}>
          <dt>Kanal und Mix</dt>
          <dd>
            {mon.resolved
              ? <Status state="connected" label="In Wave Link gefunden" />
              : <Status state="error" label={offline ? 'Wave Link nicht verbunden' : 'Nicht gefunden'} />}
            <div class="muted">{mon.mic_channel} in {mon.monitor_mix}</div>
          </dd>
          <dt>Mikrofon im Mix</dt>
          <dd>{mon.cell_present ? (mon.level === null ? 'Zelle vorhanden' : `Pegel ${Math.round(mon.level * 100)} %`) : 'Keine Zelle'}</dd>
          <dt>Mic Monitor</dt>
          <dd>{mon.mode === 'direct' ? `${mon.volume} von 255` : 'Aus'}</dd>
          <dt>Dein Mute</dt>
          <dd>{mon.user_mute ? <span class="tag mute">Stumm</span> : 'Nein'}</dd>
        </dl>
      )}
      {mon.mode === 'direct' && !unset && (
        <p class="hint">Direct: Das Mikrofon ist im Monitor-Mix absichtlich stumm gesetzt, damit du dich nicht doppelt hörst.</p>
      )}
    </section>
  );
}

const fmtTime = (t: string) => {
  const d = new Date(t);
  return Number.isNaN(d.getTime()) ? t : d.toLocaleTimeString('de-DE');
};

function Warnings({ logs, local }: { logs: LogEntry[]; local: boolean }) {
  const items = logs.filter((l) => l.level === 'warn' || l.level === 'error').slice(-5).reverse();
  return (
    <section class="panel">
      <div class="row">
        <h2 style={{ margin: 0 }}>Letzte Warnungen</h2>
        <span class="spacer" />
        {local && <a href="#/system">Log auf der Seite System</a>}
      </div>
      {items.length === 0 ? (
        <p class="muted" style={{ marginTop: '8px' }}>Keine Warnungen</p>
      ) : (
        <ul class="warn-list" style={{ marginTop: '8px' }} aria-live="polite">
          {items.map((l, i) => (
            <li key={`${l.time}-${i}`}>
              <span class="t">{fmtTime(l.time)}</span>
              <span class={`lv ${l.level}`}>{l.level === 'error' ? 'Fehler' : 'Warnung'}</span>
              <span class="m">{l.msg}</span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

export function OverviewView() {
  const s = useStore();
  const snap = s.snapshot;
  const cfg = working(s);
  const canWrite = writable(s);
  const conn = (c: Conn | undefined) => <Status state={c ?? 'disconnected'} />;

  async function selectGroup(id: string) {
    try {
      await api.postAction({ type: 'group.select', id });
    } catch (e) {
      notify(errorLines(e)[0] ?? 'Fehler');
    }
  }

  return (
    <>
      <PageHeader title="Übersicht" />
      {!snap ? (
        <p class="muted">{s.ws === 'closed' ? 'Noch keine Daten von der Bridge.' : 'Verbinde mit der Bridge …'}</p>
      ) : (
        <>
          <div class="grid grid-2">
            <section class="panel">
              <h2>Verbindungen</h2>
              <dl class="kv">
                <dt>GoXLR</dt><dd>{conn(snap.connections.goxlr)}</dd>
                <dt>Wave Link</dt><dd>{conn(snap.connections.wavelink)}</dd>
                <dt>Stream Deck</dt>
                <dd>
                  <Status
                    state={snap.connections.streamdeck_clients > 0 ? 'connected' : 'disconnected'}
                    label={snap.connections.streamdeck_clients > 0 ? `${snap.connections.streamdeck_clients} Client(s)` : 'Kein Client'}
                  />
                </dd>
                {snap.goxlr && (<><dt>Firmware</dt><dd>{snap.goxlr.firmware}</dd><dt>Seriennummer</dt><dd class="mono">{snap.goxlr.serial}</dd></>)}
              </dl>
              <h3 style={{ marginTop: '16px' }}>Mikrofon-Pegel</h3>
              {snap.goxlr ? (
                <div class="row">
                  <div class="spacer"><Meter value={snap.goxlr.mic_level / 100} label="Mikrofon-Pegel" /></div>
                  <span class="mono">{snap.goxlr.mic_level} %</span>
                </div>
              ) : (
                <p class="muted">GoXLR nicht verbunden.</p>
              )}
            </section>
            <MonitoringPanel mon={snap.monitoring} wavelink={snap.connections.wavelink} canWrite={canWrite} />
          </div>
          <section class="panel">
            <div class="row">
              <h2 style={{ margin: 0 }}>Fader</h2>
              <span class="spacer" />
              <label class="row" style={{ gap: '8px' }}>
                <span class="field-label">Aktive Gruppe</span>
                <select value={snap.active_group} class="group-select" disabled={!canWrite} onChange={(e) => void selectGroup((e.target as HTMLSelectElement).value)}>
                  {(cfg?.groups ?? []).map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
                  {!(cfg?.groups ?? []).some((g) => g.id === snap.active_group) && <option value={snap.active_group}>{snap.active_group}</option>}
                </select>
              </label>
            </div>
            <div class="faders" style={{ marginTop: '12px' }}>{snap.slots.map((sl) => <FaderCard key={sl.index} slot={sl} sim={!!snap.levelsim?.playing} />)}</div>
            <p class="hint" style={{ marginTop: '8px' }}>Links die LED-Leiste, wie sie am Gerät geschrieben ist, rechts die Faderposition. Der Wert darunter ist der Pegel in Wave Link.</p>
          </section>
          {snap.levelsim?.enabled && !snap.levelsim.playing && (
            <section class="panel" aria-live="polite">
              <h2>Pegelanzeige über Ersatzsignal angehalten</h2>
              <ul class="warn-list" style={{ marginTop: '8px' }}>
                {(snap.levelsim.problems.length ? snap.levelsim.problems : ['Wird gestartet …']).map((p, i) => (<li key={i}><span class="lv warn">Warnung</span><span class="m">{p}</span></li>))}
              </ul>
              <p class="hint">Solange ein Problem besteht, spielt die Bridge keinen Ton; die Leisten zeigen dann keinen Pegel.</p>
            </section>
          )}
          <Warnings logs={s.logs} local={!!s.session?.local} />
          <section class="panel">
            <h2>Gedrückte Tasten</h2>
            <div class="tags" aria-live="polite">
              {snap.buttons_pressed.length === 0 ? <span class="muted">Keine</span> : snap.buttons_pressed.map((b) => <span key={b} class="tag on">{b}</span>)}
            </div>
          </section>
        </>
      )}
    </>
  );
}
