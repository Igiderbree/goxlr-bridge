import { useEffect, useRef, useState } from 'preact/hooks';
import { api, errorLines, type NetworkStatus, type Role } from '../api';
import { canEnableNetwork, formatIdle, MIN_PASSWORD, parseHosts, roleLabel, validatePassword, validatePort } from '../access';
import { confirmDialog } from '../components/Dialog';
import { ErrorList, Status } from '../components/ui';
import { notify } from '../store';

async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch { ok = false; }
    ta.remove();
    return ok;
  }
}

function CopyButton(props: { text: string; label?: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      class="small"
      onClick={async () => {
        if (await copyText(props.text)) {
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        } else notify('Kopieren nicht möglich, bitte Text markieren');
      }}
    >
      {done ? 'Kopiert' : props.label ?? 'Kopieren'}
    </button>
  );
}

function PasswordForm(props: { role: Role; isSet: boolean; adminSet: boolean; onDone: () => void }) {
  const { role } = props;
  const [pw, setPw] = useState('');
  const [again, setAgain] = useState('');
  const [errs, setErrs] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const blocked = role === 'viewer' && !props.adminSet;

  async function submit(ev: Event) {
    ev.preventDefault();
    const local = validatePassword(pw, again);
    if (local.length) { setErrs(local); return; }
    setBusy(true);
    setErrs([]);
    try {
      await api.setPassword(role, pw);
      setPw(''); setAgain('');
      notify(`${roleLabel(role)}-Passwort gespeichert, Sitzungen dieser Rolle beendet`);
      props.onDone();
    } catch (e) { setErrs(errorLines(e)); }
    setBusy(false);
  }
  async function remove() {
    const ok = await confirmDialog({ title: 'Nur-Ansicht-Zugang entfernen?', body: 'Der Zugang mit diesem Passwort wird gelöscht, laufende Sitzungen dieser Rolle enden.', confirmLabel: 'Entfernen', danger: true });
    if (!ok) return;
    try { await api.removeViewerPassword(); props.onDone(); } catch (e) { setErrs(errorLines(e)); }
  }

  return (
    <form onSubmit={(e) => void submit(e)} class="pw-form" autocomplete="off">
      <h3>{role === 'admin' ? 'Administrator-Passwort' : 'Nur-Ansicht-Passwort (optional)'}</h3>
      <p class="hint">
        {props.isSet ? 'Gesetzt.' : 'Noch nicht gesetzt.'} {role === 'viewer' && 'Erlaubt nur das Ansehen, ohne Bedienung. Muss sich vom Administrator-Passwort unterscheiden. '}
        Mindestens {MIN_PASSWORD} Zeichen. Eine Änderung beendet die Sitzungen dieser Rolle.
      </p>
      {blocked && <p class="hint">Zuerst das Administrator-Passwort setzen.</p>}
      <div class="form-grid">
        <label class="field">
          <span class="field-label">{props.isSet ? 'Neues Passwort' : 'Passwort'}</span>
          <input type="password" autocomplete="new-password" value={pw} disabled={blocked} onInput={(e) => setPw((e.target as HTMLInputElement).value)} />
        </label>
        <label class="field">
          <span class="field-label">Wiederholen</span>
          <input type="password" autocomplete="new-password" value={again} disabled={blocked} onInput={(e) => setAgain((e.target as HTMLInputElement).value)} />
        </label>
      </div>
      <div class="row">
        <button type="submit" class="primary" disabled={busy || blocked || !pw}>{props.isSet ? 'Passwort ändern' : 'Passwort setzen'}</button>
        {role === 'viewer' && props.isSet && <button type="button" onClick={() => void remove()}>Zugang entfernen</button>}
      </div>
      <ErrorList lines={errs} />
    </form>
  );
}

function Firewall(props: { net: NetworkStatus }) {
  const { enable, disable } = props.net.firewall;
  return (
    <section class="panel">
      <h2>Windows-Firewall</h2>
      <p>
        Die Bridge ändert die Firewall nie selbst. Ohne Freigabe blockiert Windows Verbindungen aus dem Netzwerk. Die Regel unten gilt nur für das Netzwerkprofil „Privat“,
        nur für diesen Port ({props.net.port}) und nur für diese Programmdatei.
      </p>
      <p class="hint">Als Administrator in PowerShell ausführen (Rechtsklick auf Start, „Terminal (Administrator)“). Programmdatei: <span class="mono">{props.net.exe}</span></p>
      <h3>Freigabe einrichten</h3>
      <div class="cmd">
        <pre class="mono" tabIndex={0}>{enable.join('\n')}</pre>
        <CopyButton text={enable.join('\n')} />
      </div>
      <h3 style={{ marginTop: '16px' }}>Freigabe wieder entfernen</h3>
      <div class="cmd">
        <pre class="mono" tabIndex={0}>{disable.join('\n')}</pre>
        <CopyButton text={disable.join('\n')} />
      </div>
    </section>
  );
}

export function NetworkSection() {
  const [net, setNet] = useState<NetworkStatus | null>(null);
  const [loadErr, setLoadErr] = useState<string[]>([]);
  const [errs, setErrs] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [form, setForm] = useState<{ port: string; hours: string; hosts: string; mdns: boolean; name: string } | null>(null);
  const edited = useRef(false);

  async function refresh(resetForm = false) {
    try {
      const n = await api.network();
      setNet(n);
      setLoadErr([]);
      if (resetForm || !edited.current) {
        setForm({ port: String(n.port), hours: String(n.session_hours), hosts: n.hosts.join('\n'), mdns: n.mdns, name: n.mdns_name });
        edited.current = false;
      }
    } catch (e) { setLoadErr(errorLines(e)); }
  }
  useEffect(() => {
    void refresh(true);
    const t = setInterval(() => void refresh(), 5000);
    return () => clearInterval(t);
  }, []);

  const patch = (p: Partial<NonNullable<typeof form>>) => { edited.current = true; setForm((f) => (f ? { ...f, ...p } : f)); };

  async function put(p: Parameters<typeof api.putNetwork>[0], okText?: string) {
    setBusy(true);
    setErrs([]);
    try {
      await api.putNetwork(p);
      if (okText) notify(okText);
      await refresh(true);
    } catch (e) { setErrs(errorLines(e)); await refresh(); }
    setBusy(false);
  }

  async function saveForm() {
    if (!form) return;
    const pe = validatePort(Number(form.port));
    const he = !(Number(form.hours) >= 1) ? 'Sitzungsdauer: mindestens 1 Stunde' : null;
    const local = [pe, he].filter((x): x is string => !!x);
    if (local.length) { setErrs(local); return; }
    await put({ port: Number(form.port), session_hours: Number(form.hours), hosts: parseHosts(form.hosts), mdns: form.mdns, mdns_name: form.name }, 'Netzwerk-Einstellungen gespeichert');
  }

  async function revokeAll() {
    const ok = await confirmDialog({ title: 'Alle Sitzungen beenden?', body: 'Alle angemeldeten Geräte müssen sich neu anmelden.', confirmLabel: 'Alle abmelden', danger: true });
    if (!ok) return;
    try { await api.revokeSessions(); await refresh(); } catch (e) { setErrs(errorLines(e)); }
  }
  async function revoke(short: string) {
    try { await api.revokeSession(short); await refresh(); } catch (e) { setErrs(errorLines(e)); }
  }

  if (!net || !form) {
    return (
      <section class="panel">
        <h2>Netzwerkzugriff</h2>
        {loadErr.length ? <ErrorList lines={loadErr} title="Netzwerk-Status nicht verfügbar" /> : <p class="muted">Lade …</p>}
      </section>
    );
  }
  const listening = net.listening.length > 0;
  const urlInfo = (u: string) => net.addresses.find((a) => a.url === u)?.adapter ?? (u.includes('.local') ? 'mDNS' : 'Hostname');
  const formChanged = form.port !== String(net.port) || form.hours !== String(net.session_hours) || form.hosts !== net.hosts.join('\n') || form.mdns !== net.mdns || form.name !== net.mdns_name;

  return (
    <>
      <section class="panel">
        <h2>Netzwerkzugriff</h2>
        <ul class="notes">
          <li><strong>Kein Internetzugang:</strong> nicht per Router-Portfreigabe ins Internet stellen; von außen nur über VPN.</li>
          <li>Die Verbindung ist unverschlüsseltes HTTP, nur im vertrauenswürdigen Heimnetz nutzen.</li>
        </ul>
        <label class="check field">
          <input
            type="checkbox"
            checked={net.enabled}
            disabled={busy || (!net.enabled && !canEnableNetwork(net.password_set))}
            onChange={(e) => void put({ enabled: (e.target as HTMLInputElement).checked })}
          />
          Im Netzwerk erreichbar
        </label>
        {!net.password_set && <p class="hint">Einschalten ist erst möglich, wenn ein Administrator-Passwort gesetzt ist (unten).</p>}
        <ErrorList lines={errs} title="Nicht gespeichert" />
        <div class="row" style={{ marginTop: '8px' }}>
          {net.enabled
            ? listening ? <Status state="connected" label={`Lauscht auf ${net.listening.join(', ')}`} /> : <Status state="error" label="Lauscht nicht" />
            : <Status state="disconnected" label="Aus" />}
          {net.enabled && net.mdns && <Status state={net.mdns_active ? 'connected' : 'error'} label={net.mdns_active ? 'mDNS aktiv' : 'mDNS nicht aktiv'} />}
        </div>
        {net.errors.length > 0 && <div style={{ marginTop: '8px' }}><ErrorList lines={net.errors} title="Fehler des Netzwerk-Listeners" /></div>}
      </section>

      <section class="panel">
        <h2>Adressen</h2>
        {net.addresses.length === 0 && <p class="muted">Keine private IPv4-Adresse gefunden (Adressen werden alle 5 Sekunden neu erkannt).</p>}
        {net.urls.length > 0 && (
          <ul class="url-list">
            {net.urls.map((u) => (
              <li key={u}>
                <a href={u} target="_blank" rel="noopener" class="mono">{u}</a>
                <span class="muted spacer">{urlInfo(u)}</span>
                <CopyButton text={u} />
              </li>
            ))}
          </ul>
        )}
        {!net.enabled && net.urls.length > 0 && <p class="hint">Diese Adressen werden erst erreichbar, wenn der Zugriff eingeschaltet ist.</p>}
      </section>

      <section class="panel">
        <h2>Einstellungen</h2>
        <div class="form-grid">
          <label class="field">
            <span class="field-label">Port</span>
            <input type="number" min="1024" max="65535" value={form.port} onInput={(e) => patch({ port: (e.target as HTMLInputElement).value })} />
          </label>
          <label class="field">
            <span class="field-label">Sitzungsdauer bei Inaktivität (Stunden)</span>
            <input type="number" min="1" max="168" value={form.hours} onInput={(e) => patch({ hours: (e.target as HTMLInputElement).value })} />
          </label>
        </div>
        <label class="field">
          <span class="field-label">Zusätzliche Hostnamen (einer pro Zeile)</span>
          <textarea rows={3} value={form.hosts} placeholder="goxlr.fritz.box" onInput={(e) => patch({ hosts: (e.target as HTMLTextAreaElement).value })} />
          <span class="hint">Die Bridge akzeptiert nur Anfragen an ihre eigenen privaten Adressen, den mDNS-Namen und diese Namen.</span>
        </label>
        <div class="form-grid">
          <label class="check field"><input type="checkbox" checked={form.mdns} onChange={(e) => patch({ mdns: (e.target as HTMLInputElement).checked })} />Per mDNS-Namen auffindbar</label>
          <label class="field">
            <span class="field-label">mDNS-Name</span>
            <span class="row" style={{ flexWrap: 'nowrap' }}>
              <input type="text" value={form.name} disabled={!form.mdns} onInput={(e) => patch({ name: (e.target as HTMLInputElement).value })} />
              <span class="muted">.local</span>
            </span>
          </label>
        </div>
        <div class="row">
          <button type="button" class="primary" disabled={busy || !formChanged} onClick={() => void saveForm()}>Übernehmen</button>
          <button type="button" disabled={!formChanged} onClick={() => void refresh(true)}>Zurücksetzen</button>
        </div>
      </section>

      <section class="panel">
        <h2>Passwörter</h2>
        <PasswordForm role="admin" isSet={net.password_set} adminSet={net.password_set} onDone={() => void refresh()} />
        <hr />
        <PasswordForm role="viewer" isSet={net.viewer_password_set} adminSet={net.password_set} onDone={() => void refresh()} />
      </section>

      <section class="panel">
        <div class="row" style={{ marginBottom: '8px' }}>
          <h2 class="spacer" style={{ margin: 0 }}>Angemeldete Sitzungen</h2>
          <button type="button" disabled={net.sessions.length === 0} onClick={() => void revokeAll()}>Alle abmelden</button>
        </div>
        {net.sessions.length === 0 ? <p class="muted">Keine Sitzungen.</p> : (
          <div class="table-wrap">
            <table>
              <thead><tr><th>Rolle</th><th>Adresse</th><th>Aktivität</th><th>Gerät</th><th /></tr></thead>
              <tbody>
                {net.sessions.map((s) => (
                  <tr key={s.short}>
                    <td>{roleLabel(s.role)}</td>
                    <td class="mono">{s.ip}</td>
                    <td>{formatIdle(s.idle_seconds)}</td>
                    <td class="ua" title={s.agent}>{s.agent || '–'}</td>
                    <td class="c"><button type="button" class="small" onClick={() => void revoke(s.short)}>Widerrufen</button></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <Firewall net={net} />
    </>
  );
}
