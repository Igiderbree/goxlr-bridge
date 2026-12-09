import { useEffect, useState } from 'preact/hooks';
import { api, type UpdateInfo } from './api';
import { ConfirmHost } from './components/Dialog';
import { LoginView } from './components/Login';
import { ErrorList, LocalOnly, Lock, Status, ViewOnlyNotice } from './components/ui';
import { isNetSession, isViewer, routeAllowed, visibleRoutes } from './access';
import { discardDraft, dismissExternalChange, dismissNotice, isDirty, loadConfig, saveDraft, logout, start, useStore } from './store';
import { ButtonsView } from './views/Buttons';
import { ColoursView } from './views/Colours';
import { DeviceView } from './views/Device';
import { DisplayView } from './views/Display';
import { GroupsView } from './views/Groups';
import { OverviewView } from './views/Overview';
import { StreamDeckView } from './views/StreamDeck';
import { SystemView } from './views/System';

/** Hinweis auf eine neue Version (nur lokal; /api/update ist im Netzwerk gesperrt). Ausblenden gilt bis zur nächsten Version. */
function UpdateNotice({ active }: { active: boolean }) {
  const [u, setU] = useState<UpdateInfo | null>(null);
  const [hidden, setHidden] = useState(() => { try { return localStorage.getItem('gxb-update-hidden'); } catch { return null; } });
  useEffect(() => {
    if (!active) return;
    const load = () => api.update().then(setU).catch(() => {});
    void load();
    const t = setInterval(() => void load(), 6 * 3600 * 1000);
    return () => clearInterval(t);
  }, [active]);
  if (!u?.available || !u.latest || !u.url || hidden === u.latest) return null;
  const latest = u.latest;
  const hide = () => { try { localStorage.setItem('gxb-update-hidden', latest); } catch { /* egal */ } setHidden(latest); };
  return (
    <div class="alert alert-info" role="status">
      <strong>Version {latest} ist verfügbar</strong> (installiert: {u.current}).
      <span class="alert-actions">
        <a class="btn primary" href={u.url} target="_blank" rel="noopener noreferrer">Download-Seite öffnen</a>
        <button type="button" onClick={hide}>Ausblenden</button>
      </span>
    </div>
  );
}

const ROUTES = [
  { id: 'uebersicht', label: 'Übersicht', short: 'Übersicht', selfLock: true, view: OverviewView },
  { id: 'fadergruppen', label: 'Fadergruppen', short: 'Gruppen', selfLock: true, view: GroupsView },
  { id: 'tasten', label: 'Tasten & Encoder', short: 'Tasten', view: ButtonsView },
  { id: 'geraet', label: 'Gerät', short: 'Gerät', view: DeviceView },
  { id: 'licht', label: 'Licht & Anzeige', short: 'Licht', view: DisplayView },
  { id: 'farben', label: 'Farben', short: 'Farben', view: ColoursView },
  { id: 'streamdeck', label: 'Stream Deck', short: 'Deck', view: StreamDeckView },
  { id: 'system', label: 'System', short: 'System', view: SystemView },
] as const;

function currentRoute(): string {
  const h = location.hash.replace(/^#\/?/, '');
  return ROUTES.some((r) => r.id === h) ? h : 'uebersicht';
}

export function App() {
  const s = useStore();
  const [route, setRoute] = useState(currentRoute());

  useEffect(() => {
    start();
    const on = () => setRoute(currentRoute());
    window.addEventListener('hashchange', on);
    return () => window.removeEventListener('hashchange', on);
  }, []);

  if (!s.session) {
    return <div class="login"><p class="muted" role="status">{s.sessionError ? `${s.sessionError}. Verbindung wird erneut versucht …` : 'Lade …'}</p></div>;
  }
  if (!s.session.local && !s.session.authenticated) return <LoginView />;

  const viewer = isViewer(s.session);
  const net = isNetSession(s.session);
  const routes = visibleRoutes(ROUTES, s.session);
  const active = ROUTES.find((r) => r.id === route) ?? ROUTES[0];
  const allowed = routeAllowed(active.id, s.session);
  const View = active.view;
  const dirty = isDirty(s);
  const unreachable = s.ws === 'closed' || (s.ws === 'connecting' && s.everConnected);
  const wsConn = s.ws === 'open' ? 'connected' : s.ws === 'connecting' ? 'connecting' : 'disconnected';

  return (
    <div class="shell">
      <nav class="sidebar" aria-label="Hauptnavigation">
        <div class="brand">GoXLR Bridge</div>
        <ul>
          {routes.map((r) => (
            <li key={r.id}>
              <a href={`#/${r.id}`} aria-current={r.id === route ? 'page' : undefined}>
                <span class="nav-long">{r.label}</span>
                <span class="nav-short">{r.short}</span>
                {r.id === 'fadergruppen' && dirty && <span class="dirty-mark" title="Ungespeicherte Änderungen"> *</span>}
              </a>
            </li>
          ))}
        </ul>
        <div class="sidebar-foot">
          <Status state={wsConn} label={s.ws === 'open' ? 'Bridge verbunden' : s.ws === 'connecting' ? 'Bridge: verbindet …' : 'Bridge nicht erreichbar'} />
          {net && (
            <div class="session-line">
              <span class="muted">{viewer ? 'Nur ansehen' : 'Administrator'}</span>
              <button type="button" class="small" onClick={() => void logout()}>Abmelden</button>
            </div>
          )}
        </div>
      </nav>
      <main class="main">
        {viewer && <ViewOnlyNotice />}
        <UpdateNotice active={s.session.local && s.ws === 'open'} />
        {unreachable && (
          <div class="alert alert-warn" role="status">
            <strong>Bridge nicht erreichbar.</strong> Die Anzeige zeigt den letzten bekannten Stand. Die Verbindung wird automatisch erneut aufgebaut.
          </div>
        )}
        {s.externalChange && (
          <div class="alert alert-warn" role="status">
            <strong>Die Konfiguration wurde an anderer Stelle geändert.</strong> Dein Entwurf basiert auf dem alten Stand.
            <span class="alert-actions">
              <button type="button" onClick={() => { discardDraft(); void loadConfig(); }}>Entwurf verwerfen und neu laden</button>
              <button type="button" onClick={dismissExternalChange}>Entwurf behalten</button>
            </span>
          </div>
        )}
        {s.configError && s.ws === 'open' && !s.config && <ErrorList lines={[s.configError]} title="Konfiguration konnte nicht geladen werden" />}
        {allowed ? (
          // Ansichten bleiben lesbar; Eingaben sind bei „Nur ansehen“ gesperrt (Auswahl-Elemente einzelner Ansichten liegen bewusst außerhalb).
          <Lock locked={viewer && !('selfLock' in active)}><View key={active.id} /></Lock>
        ) : (
          <LocalOnly title={active.label} />
        )}
        {dirty && !viewer && (
          <div class="savebar" role="region" aria-label="Ungespeicherte Änderungen">
            <div class="savebar-main">
              <span>Ungespeicherte Änderungen</span>
              <span class="savebar-actions">
                <button type="button" onClick={discardDraft} disabled={s.saving}>Verwerfen</button>
                <button type="button" class="primary" onClick={() => void saveDraft()} disabled={s.saving}>
                  {s.saving ? 'Speichert …' : 'Speichern'}
                </button>
              </span>
            </div>
            <ErrorList lines={s.saveErrors} title="Speichern nicht möglich" />
          </div>
        )}
      </main>
      {s.notice && (
        <div class="toast" role="status" onClick={dismissNotice}>{s.notice}</div>
      )}
      <ConfirmHost />
    </div>
  );
}