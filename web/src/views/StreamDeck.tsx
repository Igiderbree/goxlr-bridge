import { useEffect, useState } from 'preact/hooks';
import { api, errorLines, PLUGIN_URL, type StreamDeckInfo } from '../api';
import { ErrorList, Loading, PageHeader, Status } from '../components/ui';
import { notify, useStore } from '../store';

export function StreamDeckView() {
  const s = useStore();
  const [info, setInfo] = useState<StreamDeckInfo | null>(null);
  const [err, setErr] = useState<string[]>([]);
  const [show, setShow] = useState(false);

  useEffect(() => {
    if (s.ws !== 'open') return;
    api.streamdeck().then((i) => { setInfo(i); setErr([]); }).catch((e) => setErr(errorLines(e)));
  }, [s.ws]);

  const clients = s.snapshot?.connections.streamdeck_clients ?? info?.clients ?? 0;

  async function copy() {
    if (!info) return;
    try { await navigator.clipboard.writeText(info.token); notify('Token kopiert'); } catch { setShow(true); notify('Kopieren nicht möglich, Token ist jetzt sichtbar'); }
  }

  return (
    <>
      <PageHeader title="Stream Deck" />
      <ErrorList lines={err} title="Daten nicht verfügbar" />
      {!info && !err.length && <Loading />}
      {info && (
        <>
          <div class="grid grid-2">
            <section class="panel">
              <h2>Verbindung</h2>
              <Status state={clients > 0 ? 'connected' : 'disconnected'} label={clients > 0 ? `${clients} Client(s) verbunden` : 'Kein Client verbunden'} />
            </section>
            <section class="panel">
              <h2>Token</h2>
              <p class="hint">Das Plugin braucht dieses Token, um sich bei der Bridge anzumelden. Nicht weitergeben.</p>
              <div class="row">
                <input type={show ? 'text' : 'password'} readOnly value={info.token} class="secret" aria-label="Token" style={{ flex: 1 }} />
                <button type="button" onClick={() => setShow(!show)} aria-pressed={show}>{show ? 'Verbergen' : 'Anzeigen'}</button>
                <button type="button" onClick={() => void copy()}>Kopieren</button>
              </div>
            </section>
          </div>
          <section class="panel">
            <h2>Plugin</h2>
            <div class="row" style={{ marginBottom: '8px' }}>
              <a class="btn primary" style={{ background: 'var(--accent)', color: 'var(--accent-fg)', borderColor: 'var(--accent)' }} href={info.plugin_url || PLUGIN_URL} download aria-disabled={!info.plugin_available}>
                Plugin herunterladen
              </a>
              {!info.plugin_available && <span class="muted">Diese Bridge enthält kein Plugin.</span>}
            </div>
            <ol>
              <li>Die heruntergeladene Datei (.streamDeckPlugin) per Doppelklick öffnen. Die Stream-Deck-Software installiert das Plugin.</li>
              <li>Im Plugin eine Aktion auf eine Taste ziehen und das Token oben eintragen.</li>
              <li>Die Bridge muss laufen. Der Port steht standardmäßig auf 47800.</li>
              <li>Der Status oben zeigt, sobald das Plugin verbunden ist.</li>
            </ol>
          </section>
        </>
      )}
    </>
  );
}
