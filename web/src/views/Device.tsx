import { useState } from 'preact/hooks';
import { api, errorLines, ROUTING_INPUTS, ROUTING_OUTPUTS, type MicType } from '../api';
import { confirmDialog } from '../components/Dialog';
import { ErrorList, Field, Loading, PageHeader } from '../components/ui';
import { GAIN_JUMP_DB, monitorOn } from '../logic';
import { edit, notify, useStore, working } from '../store';

const IN_LABEL: Record<string, string> = {
  mic: 'Mikrofon', line_in: 'Line In', console: 'Konsole', system: 'System', game: 'Spiel', chat: 'Chat', music: 'Musik', sample: 'Sampler',
};
const OUT_LABEL: Record<string, string> = {
  headphones: 'Kopfhörer', broadcast: 'Stream-Mix', chat_mic: 'Chat-Mikrofon', sampler: 'Sampler', line_out: 'Line Out',
};
const MIC_LABEL: Record<MicType, string> = { dynamic: 'Dynamisch', condenser: 'Kondensator', jack: 'Klinke' };

export function DeviceView() {
  const s = useStore();
  const cfg = working(s);
  const [busy, setBusy] = useState(false);
  const [applyErr, setApplyErr] = useState<string[]>([]);
  if (!cfg) return (<><PageHeader title="Gerät" /><Loading /></>);

  const saved = s.config!;
  const gain = cfg.device.mic.gain;
  const gainDelta = gain - saved.device.mic.gain;
  const hp = cfg.device.volumes['headphones'] ?? 0;
  const hpRaised = hp > (saved.device.volumes['headphones'] ?? 0);

  const setGain = (v: number) => edit((c) => { c.device.mic.gain = Math.min(72, Math.max(0, Math.round(v))); });
  const monOn = monitorOn(cfg);
  const mon = cfg.device.volumes['mic_monitor'] ?? 0;
  const setMon = (v: number) => edit((c) => { c.device.volumes['mic_monitor'] = Math.min(255, Math.max(0, Math.round(v))); });
  const setMonOn = (on: boolean) => toggle('mic', 'headphones', on);
  const setHp = (v: number) => edit((c) => { c.device.volumes['headphones'] = Math.min(255, Math.max(0, Math.round(v))); });

  function toggle(i: string, o: string, on: boolean) {
    edit((c) => {
      const cur = new Set(c.device.routing[i] ?? []);
      if (on) cur.add(o); else cur.delete(o);
      const list = ROUTING_OUTPUTS.filter((x) => cur.has(x));
      // Unbekannte Ausgänge aus der Konfiguration bleiben erhalten.
      const extra = (c.device.routing[i] ?? []).filter((x) => !(ROUTING_OUTPUTS as readonly string[]).includes(x));
      if (list.length + extra.length) c.device.routing[i] = [...list, ...extra]; else delete c.device.routing[i];
    });
  }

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
        <h2>Direct Monitoring</h2>
        <p class="hint">Das Mikrofon geht direkt im GoXLR auf den Kopfhörer, ohne Umweg über Wave Link und mit minimaler Latenz. Standard: aus.</p>
        <label class="check">
          <input type="checkbox" checked={monOn} onChange={(e) => setMonOn((e.target as HTMLInputElement).checked)} />
          <span>Mikrofon direkt auf den Kopfhörer legen</span>
        </label>
        <Field label="Mic-Monitor-Pegel (0 bis 255)">
          <div class="row">
            <input type="range" min="0" max="255" step="1" value={mon} disabled={!monOn} style={{ flex: 1 }} aria-label="Mic-Monitor-Pegel Regler" onInput={(e) => setMon(Number((e.target as HTMLInputElement).value))} />
            <input type="number" min="0" max="255" step="1" value={mon} disabled={!monOn} style={{ width: '72px' }} aria-label="Mic-Monitor-Pegel Wert" onInput={(e) => setMon(Number((e.target as HTMLInputElement).value))} />
          </div>
        </Field>
        <div class="alert alert-info" role="note">
          Bei Direct Monitoring das Mikrofon in Wave Link nicht im Monitor-Mix (Personal Mix) verwenden, sonst hörst du dich doppelt. Der Mic-Monitor-Pegel gilt nur für diesen direkten Weg; der Kopfhörerpegel oben bleibt der Gesamtpegel.
        </div>
        {monOn && mon === 0 && <div class="alert alert-warn" role="note">Direct Monitoring ist an, der Pegel steht aber auf 0: du hörst dich nicht.</div>}
      </section>
      <section class="panel">
        <h2>Routing</h2>
        <p class="hint">Zeile: Eingang, Spalte: Ausgang.</p>
        <div style={{ overflowX: 'auto' }}>
          <table>
            <thead>
              <tr>
                <th scope="col">Eingang</th>
                {ROUTING_OUTPUTS.map((o) => <th key={o} scope="col" class="c">{OUT_LABEL[o]}</th>)}
              </tr>
            </thead>
            <tbody>
              {ROUTING_INPUTS.map((i) => (
                <tr key={i}>
                  <th scope="row">{IN_LABEL[i]}</th>
                  {ROUTING_OUTPUTS.map((o) => (
                    <td key={o} class="c">
                      <input
                        type="checkbox"
                        aria-label={`${IN_LABEL[i]} nach ${OUT_LABEL[o]}`}
                        checked={(cfg.device.routing[i] ?? []).includes(o)}
                        onChange={(e) => toggle(i, o, (e.target as HTMLInputElement).checked)}
                      />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </>
  );
}
