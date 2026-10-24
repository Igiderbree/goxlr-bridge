import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';

/** Modaler Dialog auf Basis von <dialog>: Escape und Fokusfalle kommen vom Browser. */
export function Dialog(props: { title: string; onClose: () => void; children: ComponentChildren; actions: ComponentChildren }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    if (d && !d.open) d.showModal();
  }, []);
  return (
    <dialog ref={ref} class="dialog" onCancel={(e) => { e.preventDefault(); props.onClose(); }} onClose={props.onClose}>
      <h2>{props.title}</h2>
      <div class="dialog-body">{props.children}</div>
      <div class="dialog-actions">{props.actions}</div>
    </dialog>
  );
}

interface ConfirmOptions {
  title: string;
  body: string[] | string;
  confirmLabel?: string;
  danger?: boolean;
}
interface Pending extends ConfirmOptions {
  resolve: (ok: boolean) => void;
}

let setPending: ((p: Pending | null) => void) | null = null;

export function confirmDialog(o: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => {
    if (!setPending) return resolve(window.confirm(Array.isArray(o.body) ? o.body.join('\n') : o.body));
    setPending({ ...o, resolve });
  });
}

/** Einmal in App einbinden. */
export function ConfirmHost() {
  const [p, set] = useState<Pending | null>(null);
  useEffect(() => {
    setPending = set;
    return () => {
      setPending = null;
    };
  }, []);
  if (!p) return null;
  const done = (ok: boolean) => {
    p.resolve(ok);
    set(null);
  };
  const lines = Array.isArray(p.body) ? p.body : [p.body];
  return (
    <Dialog
      title={p.title}
      onClose={() => done(false)}
      actions={
        <>
          <button type="button" onClick={() => done(false)}>Abbrechen</button>
          <button type="button" class={p.danger ? 'danger' : 'primary'} onClick={() => done(true)}>
            {p.confirmLabel ?? 'Bestätigen'}
          </button>
        </>
      }
    >
      {lines.map((l) => <p key={l}>{l}</p>)}
    </Dialog>
  );
}
