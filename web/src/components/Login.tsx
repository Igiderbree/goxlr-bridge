import { useState } from 'preact/hooks';
import { ApiError } from '../api';
import { loginErrorMessage } from '../access';
import { login, getState } from '../store';

/** Anmeldung für den Zugriff aus dem Netzwerk. */
export function LoginView() {
  const [pw, setPw] = useState('');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const loadErr = getState().sessionError;

  async function submit(ev: Event) {
    ev.preventDefault();
    if (busy || !pw) return;
    setBusy(true);
    setErr(null);
    try {
      await login(pw);
      setPw('');
    } catch (e) {
      if (e instanceof ApiError) setErr(loginErrorMessage(e.status, e.retryAfter));
      else setErr(loginErrorMessage(0));
    } finally {
      setBusy(false);
    }
  }

  return (
    <main class="login">
      <form class="panel login-box" onSubmit={(e) => void submit(e)}>
        <h1>GoXLR Bridge</h1>
        <p class="muted">Anmeldung für den Zugriff im Netzwerk.</p>
        <label class="field">
          <span class="field-label">Passwort</span>
          <input
            type="password"
            autocomplete="current-password"
            value={pw}
            onInput={(e) => setPw((e.target as HTMLInputElement).value)}
            autofocus
          />
        </label>
        {(err || loadErr) && <div class="alert alert-error" role="alert">{err ?? loadErr}</div>}
        <button type="submit" class="primary wide" disabled={busy || !pw}>{busy ? 'Anmelden …' : 'Anmelden'}</button>
      </form>
    </main>
  );
}
