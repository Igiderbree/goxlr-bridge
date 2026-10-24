import { useEffect, useState } from 'preact/hooks';
import { ConfirmHost } from './components/Dialog';
import { ErrorList, Status } from './components/ui';
import { discardDraft, dismissExternalChange, dismissNotice, isDirty, loadConfig, saveDraft, start, useStore } from './store';
import { ButtonsView } from './views/Buttons';
import { DeviceView } from './views/Device';
import { DisplayView } from './views/Display';
import { GroupsView } from './views/Groups';
import { OverviewView } from './views/Overview';
import { StreamDeckView } from './views/StreamDeck';
import { SystemView } from './views/System';

const ROUTES = [
  { id: 'uebersicht', label: 'Übersicht', view: OverviewView },
  { id: 'fadergruppen', label: 'Fadergruppen', view: GroupsView },
  { id: 'tasten', label: 'Tasten & Encoder', view: ButtonsView },
  { id: 'geraet', label: 'Gerät', view: DeviceView },
  { id: 'licht', label: 'Licht & Anzeige', view: DisplayView },
  { id: 'streamdeck', label: 'Stream Deck', view: StreamDeckView },
  { id: 'system', label: 'System', view: SystemView },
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

  const active = ROUTES.find((r) => r.id === route) ?? ROUTES[0];
  const View = active.view;
  const dirty = isDirty(s);
  const unreachable = s.ws === 'closed' || (s.ws === 'connecting' && s.everConnected);
  const wsConn = s.ws === 'open' ? 'connected' : s.ws === 'connecting' ? 'connecting' : 'disconnected';

  return (
    <div class="shell">
      <nav class="sidebar" aria-label="Hauptnavigation">
        <div class="brand">GoXLR Bridge</div>
        <ul>
          {ROUTES.map((r) => (
            <li key={r.id}>
              <a href={`#/${r.id}`} aria-current={r.id === route ? 'page' : undefined}>
                {r.label}
                {r.id === 'fadergruppen' && dirty && <span class="dirty-mark" title="Ungespeicherte Änderungen"> *</span>}
              </a>
            </li>
          ))}
        </ul>
        <div class="sidebar-foot">
          <Status state={wsConn} label={s.ws === 'open' ? 'Bridge verbunden' : s.ws === 'connecting' ? 'Bridge: verbindet …' : 'Bridge nicht erreichbar'} />
        </div>
      </nav>
      <main class="main">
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
        <View key={active.id} />
        {dirty && (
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
