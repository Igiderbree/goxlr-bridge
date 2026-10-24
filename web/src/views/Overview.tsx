import { api, errorLines, type Conn, type SlotState } from '../api';
import { Meter, PageHeader, Status } from '../components/ui';
import { notify, useStore, working } from '../store';

function FaderCard({ slot }: { slot: SlotState }) {
  const empty = slot.target === null;
  const pct = Math.round((slot.fader / 255) * 100);
  const levelPct = slot.level === null ? null : Math.round(slot.level * 100);
  return (
    <div class={`fader${slot.muted ? ' muted' : ''}${empty ? ' empty' : ''}`} style={{ '--swatch': slot.color ?? undefined } as never}>
      <div class="fader-name" title={slot.name ?? ''}>{empty ? `Slot ${slot.index + 1} (leer)` : slot.name ?? `Slot ${slot.index + 1}`}</div>
      <div class="fader-track" role="meter" aria-label={`Fader ${slot.index + 1}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
        <div class="fader-fill" style={{ height: `${pct}%` }} />
      </div>
      <div class="fader-value">{levelPct === null ? '–' : `${levelPct} %`}</div>
      <div class="muted mono">Fader {slot.fader}</div>
      <div class="tags">
        {slot.muted && <span class="tag mute">Stumm</span>}
        {slot.touched && <span class="tag on">Berührt</span>}
      </div>
    </div>
  );
}

export function OverviewView() {
  const s = useStore();
  const snap = s.snapshot;
  const cfg = working(s);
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
            </section>
            <section class="panel">
              <h2>Aktive Gruppe</h2>
              <label class="field">
                <span class="field-label">Gruppe</span>
                <select value={snap.active_group} onChange={(e) => void selectGroup((e.target as HTMLSelectElement).value)}>
                  {(cfg?.groups ?? []).map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
                  {!(cfg?.groups ?? []).some((g) => g.id === snap.active_group) && <option value={snap.active_group}>{snap.active_group}</option>}
                </select>
              </label>
              <h3>Mikrofon-Pegel</h3>
              {snap.goxlr ? (
                <div class="row">
                  <div class="spacer"><Meter value={snap.goxlr.mic_level / 100} label="Mikrofon-Pegel" /></div>
                  <span class="mono">{snap.goxlr.mic_level}</span>
                </div>
              ) : (
                <p class="muted">GoXLR nicht verbunden.</p>
              )}
            </section>
          </div>
          <section class="panel">
            <h2>Fader</h2>
            <div class="faders">{snap.slots.map((sl) => <FaderCard key={sl.index} slot={sl} />)}</div>
          </section>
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
