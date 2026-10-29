import { describeAction, type TargetAction } from '../targets';
import type { ComponentChildren } from 'preact';
import type { Conn } from '../api';
import { isColor } from '../logic';

const CONN_TEXT: Record<Conn, string> = {
  connected: 'Verbunden',
  connecting: 'Verbindet …',
  disconnected: 'Getrennt',
};

/** Statuspunkt mit Text; Zustand ist nie nur Farbe (Form + Text). */
export function Status(props: { state: Conn | 'error'; label?: string }) {
  const text = props.label ?? (props.state === 'error' ? 'Fehler' : CONN_TEXT[props.state]);
  return (
    <span class={`status status-${props.state}`}>
      <span class="dot" aria-hidden="true" />
      {text}
    </span>
  );
}

export function PageHeader(props: { title: string; children?: ComponentChildren }) {
  return (
    <header class="page-header">
      <h1>{props.title}</h1>
      {props.children}
    </header>
  );
}

export function Field(props: { label: string; hint?: string; children: ComponentChildren; wide?: boolean }) {
  return (
    <label class={`field${props.wide ? ' wide' : ''}`}>
      <span class="field-label">{props.label}</span>
      {props.children}
      {props.hint && <span class="hint">{props.hint}</span>}
    </label>
  );
}

export function ErrorList(props: { lines: string[]; title?: string }) {
  if (!props.lines.length) return null;
  return (
    <div class="alert alert-error" role="alert">
      {props.title && <strong>{props.title}</strong>}
      <ul>{props.lines.map((l) => <li key={l}>{l}</li>)}</ul>
    </div>
  );
}

/** Farbwahl mit „automatisch“ (null). */
export function ColorField(props: { value: string | null; onChange: (v: string | null) => void; label: string; fallback?: string | null }) {
  const v = props.value;
  const shown = v && isColor(v) ? v : (props.fallback && isColor(props.fallback) ? props.fallback : '#808080');
  return (
    <div class="field">
      <span class="field-label">{props.label}</span>
      <div class="color-row">
        <input
          type="color"
          aria-label={`${props.label}: Farbe`}
          value={shown.toLowerCase()}
          onInput={(e) => props.onChange((e.target as HTMLInputElement).value.toUpperCase())}
        />
        <span class="mono">{v ?? 'automatisch'}</span>
        {v !== null && (
          <button type="button" class="link" onClick={() => props.onChange(null)}>Zurücksetzen</button>
        )}
      </div>
    </div>
  );
}

/** Waagerechter Balken 0..1. */
export function Meter(props: { value: number; label: string; color?: string | null }) {
  const pct = Math.round(Math.min(1, Math.max(0, props.value)) * 100);
  return (
    <div class="meter" role="meter" aria-label={props.label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
      <div class="meter-fill" style={{ width: `${pct}%`, background: props.color ?? undefined }} />
    </div>
  );
}

export function Loading(props: { text?: string }) {
  return <p class="muted">{props.text ?? 'Lade …'}</p>;
}

export function actionSummary(a: { type: string; [k: string]: unknown } | undefined, labels: Map<string, string>): string {
  if (!a || a.type === 'noop') return 'Keine Aktion';
  if (a.type === 'target' && a.target && a.op) return `Ziel: ${describeAction(a as unknown as TargetAction)}`;
  const base = labels.get(a.type) ?? a.type;
  const params = Object.entries(a)
    .filter(([k]) => k !== 'type')
    .map(([k, v]) => (k === 'slot' ? `Slot ${Number(v) + 1}` : typeof v === 'boolean' ? (v ? 'ja' : 'nein') : String(v)));
  return params.length ? `${base} (${params.join(', ')})` : base;
}

/** Sperrt alle Bedienelemente darin (Rolle „Nur Ansicht“). Bleibt ohne Sperre unsichtbar im Layout. */
export function Lock(props: { locked: boolean; children: ComponentChildren }) {
  return <fieldset class="lock" disabled={props.locked}>{props.children}</fieldset>;
}

/** Hinweisband für die Rolle „Nur Ansicht“. */
export function ViewOnlyNotice() {
  return (
    <div class="alert alert-info" role="status">
      <strong>Nur ansehen.</strong> Mit diesem Zugang lässt sich der Zustand einsehen, aber nichts ändern oder bedienen.
    </div>
  );
}

/** Ersatz für Seiten, die nur am PC verfügbar sind. */
export function LocalOnly(props: { title: string }) {
  return (
    <>
      <PageHeader title={props.title} />
      <section class="panel">
        <h2>Nur am PC verfügbar</h2>
        <p class="muted">Diese Seite lässt sich nur direkt auf dem Rechner öffnen, auf dem die Bridge läuft, nicht über das Netzwerk.</p>
        <a class="btn" href="#/uebersicht">Zur Übersicht</a>
      </section>
    </>
  );
}
