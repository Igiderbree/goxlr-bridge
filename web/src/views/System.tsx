import { useEffect, useRef, useState } from 'preact/hooks';
import { api, errorLines, EXPORT_URL, type BackupInfo, type Config, type LatencyReport, type SystemInfo, type UpdateInfo, type VersionInfo } from '../api';
import { confirmDialog } from '../components/Dialog';
import { ErrorList, PageHeader } from '../components/ui';
import { NetworkSection } from './Network';
import { getState, isDirty, loadConfig, notify, putConfig, useStore } from '../store';

function fmtTime(t: string): string {
  const d = new Date(t);
  return isNaN(d.getTime()) ? t : d.toLocaleString('de-DE');
}
const fmtSize = (n: number) => (n < 1024 ? `${n} B` : `${(n / 1024).toFixed(1)} KB`);

function Logs() {
  const s = useStore();
  const [level, setLevel] = useState<'all' | 'warn' | 'error'>('all');
  const [follow, setFollow] = useState(true);
  const box = useRef<HTMLDivElement>(null);
  const rows = s.logs.filter((l) => level === 'all' || (level === 'warn' ? l.level !== 'info' : l.level === 'error'));
  useEffect(() => {
    if (follow && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [rows.length, follow]);
  return (
    <section class="panel">
      <div class="row" style={{ marginBottom: '8px' }}>
        <h2 class="spacer" style={{ margin: 0 }}>Logs</h2>
        <select aria-label="Stufe" value={level} onChange={(e) => setLevel((e.target as HTMLSelectElement).value as typeof level)} style={{ width: 'auto' }}>
          <option value="all">Alle</option>
          <option value="warn">Warnungen und Fehler</option>
          <option value="error">Nur Fehler</option>
        </select>
        <label class="check"><input type="checkbox" checked={follow} onChange={(e) => setFollow((e.target as HTMLInputElement).checked)} />Mitscrollen</label>
      </div>
      <div class="log" ref={box} role="log" aria-label="Protokoll">
        {rows.length === 0 && <div class="muted">Keine Einträge.</div>}
        {rows.map((l, i) => (
          <div key={i} class={l.level}>
            <span class="t">{new Date(l.time).toLocaleTimeString('de-DE')}</span>
            <span class="lv">{l.level.toUpperCase()}</span>
            {l.msg}
          </div>
        ))}
      </div>
    </section>
  );
}

const LATENCY_ROWS: [keyof LatencyReport['stages'], string][] = [
  ['detect', 'Treiber meldet bis Wert gelesen'],
  ['read', 'davon Anfrage ans Gerät'],
  ['core', 'in den Kern'],
  ['hold', 'Warten auf den Sendetakt'],
  ['wl_queue', 'bis zum Schreiben an Wave Link'],
  ['to_wire', 'Gesamt bis an Wave Link geschrieben'],
  ['wl_reply', 'Antwort von Wave Link'],
  ['to_reply', 'Gesamt bis Wave Link geantwortet hat'],
];

/** Fader-Latenz: bewegt man den Fader von Hand, misst die Bridge den Weg bis Wave Link. Schreibt nichts. */
function LatencySection() {
  const [r, setR] = useState<LatencyReport | null>(null);
  async function act(f: () => Promise<LatencyReport>) {
    try { setR(await f()); } catch (e) { notify(errorLines(e)[0] ?? 'Fehler'); }
  }
  return (
    <section class="panel">
      <h2>Fader-Latenz messen</h2>
      <p class="hint">Starten, einige Sekunden Fader bewegen, Ergebnis ansehen. Es wird nur mitgemessen, nichts verändert.</p>
      <div class="row">
        <button type="button" onClick={() => void act(() => api.latencyAction('start'))}>Messung starten</button>
        <button type="button" onClick={() => void act(() => api.latencyAction('stop'))}>Beenden und anzeigen</button>
        <button type="button" onClick={() => void act(() => api.latencyGet())}>Zwischenstand</button>
      </div>
      {r && (
        <table class="table" style={{ marginTop: '12px' }}>
          <thead><tr><th>Abschnitt ({r.samples} Proben)</th><th>Median ms</th><th>95 % ms</th><th>Max ms</th></tr></thead>
          <tbody>
            {LATENCY_ROWS.map(([k, label]) => (
              <tr key={k}><td>{label}</td><td>{r.stages[k].p50 ?? '-'}</td><td>{r.stages[k].p95 ?? '-'}</td><td>{r.stages[k].max ?? '-'}</td></tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function UpdateSection() {
  const [u, setU] = useState<UpdateInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const load = () => api.update().then(setU).catch(() => setU(null));
  useEffect(() => { void load(); }, []);
  async function change(body: { check?: boolean; now?: boolean }) {
    setBusy(true);
    try {
      setU(await api.setUpdate(body));
      // die Prüfung läuft im Hintergrund; das Ergebnis kurz danach abholen
      if (body.now || body.check) for (const ms of [1500, 4000, 10000]) setTimeout(() => void load(), ms);
    } catch (e) { notify(errorLines(e)[0] ?? 'Fehler'); }
    setBusy(false);
  }
  const checked = u?.checked_at ? new Date(u.checked_at * 1000).toLocaleString('de-DE') : null;
  return (
    <section class="panel">
      <h2>Updates</h2>
      <label class="check field">
        <input type="checkbox" checked={u?.check ?? false} disabled={!u || busy} onChange={(e) => void change({ check: (e.target as HTMLInputElement).checked })} />
        Täglich nach neuen Versionen suchen
      </label>
      <p class="hint">Fragt einmal am Tag bei GitHub nach der neuesten veröffentlichten Version. Es wird nichts heruntergeladen oder installiert; eine neue Version meldet die Bridge einmal unten rechts und hier.</p>
      <dl class="kv">
        <dt>Installiert</dt><dd>{u?.current ?? '–'}</dd>
        <dt>Neueste</dt><dd>{u?.latest ?? (u?.repo ? 'noch keine veröffentlicht' : '–')}</dd>
        <dt>Zuletzt geprüft</dt><dd>{checked ?? '–'}</dd>
      </dl>
      {u && !u.repo && <p class="hint">In dieser Fassung ist kein GitHub-Repository eingetragen, die Prüfung ist deshalb aus.</p>}
      {u?.error && u.repo && <p class="hint">Letzte Prüfung fehlgeschlagen: {u.error}</p>}
      <div class="row">
        {u?.available && u.url && <a class="btn primary" href={u.url} target="_blank" rel="noopener noreferrer">Version {u.latest} herunterladen</a>}
        <button type="button" disabled={!u?.repo || busy} onClick={() => void change({ now: true })}>Jetzt prüfen</button>
      </div>
    </section>
  );
}

export function SystemView() {
  const s = useStore();
  const [sys, setSys] = useState<SystemInfo | null>(null);
  const [ver, setVer] = useState<VersionInfo | null>(null);
  const [backups, setBackups] = useState<BackupInfo[] | null>(null);
  const [err, setErr] = useState<string[]>([]);
  const [importErr, setImportErr] = useState<string[]>([]);
  const file = useRef<HTMLInputElement>(null);

  async function refresh() {
    try {
      const [a, b, c] = await Promise.all([api.system(), api.version(), api.backups()]);
      setSys(a); setVer(b); setBackups(c); setErr([]);
    } catch (e) { setErr(errorLines(e)); }
  }
  useEffect(() => { if (s.ws === 'open') void refresh(); }, [s.ws]);

  async function autostart(enabled: boolean) {
    try {
      await api.setAutostart(enabled);
      setSys((p) => (p ? { ...p, autostart: { enabled } } : p));
    } catch (e) { notify(errorLines(e)[0] ?? 'Fehler'); }
  }

  async function restore(b: BackupInfo) {
    const ok = await confirmDialog({
      title: 'Backup wiederherstellen?',
      body: [`${b.name} (${fmtTime(b.time)}) ersetzt die aktuelle Konfiguration.`, ...(isDirty(s) ? ['Dein ungespeicherter Entwurf geht verloren.'] : [])],
      confirmLabel: 'Wiederherstellen',
      danger: true,
    });
    if (!ok) return;
    try {
      await api.restoreBackup(b.name);
      await loadConfig();
      notify('Backup wiederhergestellt');
      void refresh();
    } catch (e) { setErr(errorLines(e)); }
  }

  async function onImport(ev: Event) {
    const input = ev.target as HTMLInputElement;
    const f = input.files?.[0];
    input.value = '';
    if (!f) return;
    setImportErr([]);
    let cfg: Config;
    try {
      cfg = JSON.parse(await f.text()) as Config;
      if (typeof cfg !== 'object' || cfg === null || !Array.isArray(cfg.groups)) throw new Error('x');
    } catch {
      setImportErr(['Die Datei ist keine gültige Konfiguration (JSON mit „groups“ erwartet).']);
      return;
    }
    const ok = await confirmDialog({
      title: 'Konfiguration importieren?',
      body: [`„${f.name}“ ersetzt die aktuelle Konfiguration. Vorher wird ein Backup angelegt.`, 'Ein maskiertes Token („***“) behält das bestehende Token.', ...(isDirty(s) ? ['Dein ungespeicherter Entwurf geht verloren.'] : [])],
      confirmLabel: 'Importieren',
      danger: true,
    });
    if (!ok) return;
    if (await putConfig(cfg)) void refresh();
    else setImportErr(getState().saveErrors);
  }

  return (
    <>
      <PageHeader title="System" />
      <ErrorList lines={err} title="Daten nicht verfügbar" />
      <div class="grid grid-2">
        <section class="panel">
          <h2>Allgemein</h2>
          <label class="check field">
            <input type="checkbox" checked={sys?.autostart.enabled ?? false} disabled={!sys} onChange={(e) => void autostart((e.target as HTMLInputElement).checked)} />
            Mit Windows starten
          </label>
          <dl class="kv">
            <dt>Version</dt><dd>{ver ? `${ver.version} (API ${ver.api_version}, Schema ${ver.schema_version})` : '–'}</dd>
            <dt>Konfiguration</dt><dd class="mono">{sys?.config_path ?? '–'}</dd>
          </dl>
        </section>
        <section class="panel">
          <h2>Export und Import</h2>
          <p class="hint">Der Export enthält das Token nicht (maskiert).</p>
          <div class="row">
            <a class="btn" href={EXPORT_URL} download="goxlr-bridge-config.json">Konfiguration exportieren</a>
            <button type="button" onClick={() => file.current?.click()}>Konfiguration importieren …</button>
            <input ref={file} type="file" accept="application/json,.json" hidden onChange={(e) => void onImport(e)} />
          </div>
          <div style={{ marginTop: '8px' }}><ErrorList lines={importErr} title="Import fehlgeschlagen" /></div>
        </section>
      </div>
      <UpdateSection />
      <NetworkSection />
      <section class="panel">
        <h2>Backups</h2>
        {!backups ? <p class="muted">Lade …</p> : backups.length === 0 ? <p class="muted">Keine Backups vorhanden.</p> : (
          <table>
            <thead><tr><th>Datei</th><th>Zeit</th><th>Größe</th><th /></tr></thead>
            <tbody>
              {backups.map((b) => (
                <tr key={b.name}>
                  <td class="mono">{b.name}</td><td>{fmtTime(b.time)}</td><td>{fmtSize(b.size)}</td>
                  <td class="c"><button type="button" class="small" onClick={() => void restore(b)}>Wiederherstellen</button></td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
      <Logs />
      <LatencySection />
    </>
  );
}
