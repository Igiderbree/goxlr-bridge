import { useRef } from 'preact/hooks';
import type { Curve } from '../api';
import { evalCurve, insertPoint, movePoint, round, seedPoints, validatePoints } from '../logic';

const S = 200; // Zeichenfläche
const PAD = 16;
const px = (v: number) => PAD + v * S;
const py = (v: number) => PAD + (1 - v) * S;

export function CurveEditor(props: { curve: Curve; onChange: (c: Curve) => void }) {
  const { curve, onChange } = props;
  const svg = useRef<SVGSVGElement>(null);
  const drag = useRef<number | null>(null);

  const samples = Array.from({ length: 41 }, (_, i) => i / 40);
  const path = samples.map((x, i) => `${i ? 'L' : 'M'}${px(x).toFixed(1)},${py(evalCurve(curve, x)).toFixed(1)}`).join(' ');
  const points = curve.type === 'points' ? curve.points : null;

  function setType(t: Curve['type']) {
    if (t === 'linear') onChange({ type: 'linear' });
    else if (t === 'log') onChange({ type: 'log', k: curve.type === 'log' ? curve.k : 2 });
    else onChange({ type: 'points', points: seedPoints(curve) });
  }
  const setPoints = (p: [number, number][]) => onChange({ type: 'points', points: p });

  function toXY(ev: PointerEvent): [number, number] {
    const r = svg.current!.getBoundingClientRect();
    const k = (S + 2 * PAD) / r.width;
    return [((ev.clientX - r.left) * k - PAD) / S, 1 - ((ev.clientY - r.top) * k - PAD) / S];
  }

  const errs = points ? validatePoints(points) : [];

  return (
    <div>
      <div class="row" style={{ marginBottom: '8px' }}>
        <label class="field" style={{ margin: 0, width: '200px' }}>
          <span class="field-label">Kurve</span>
          <select value={curve.type} onChange={(e) => setType((e.target as HTMLSelectElement).value as Curve['type'])}>
            <option value="linear">Linear</option>
            <option value="log">Logarithmisch (k)</option>
            <option value="points">Eigene Stützpunkte</option>
          </select>
        </label>
        {curve.type === 'log' && (
          <label class="field" style={{ margin: 0, width: '96px' }}>
            <span class="field-label">k (&gt; 0)</span>
            <input type="number" step="0.1" min="0.1" value={curve.k} onInput={(e) => onChange({ type: 'log', k: Number((e.target as HTMLInputElement).value) })} />
          </label>
        )}
      </div>
      <div class="curve-wrap">
        <svg
          ref={svg}
          class="curve-svg"
          viewBox={`0 0 ${S + 2 * PAD} ${S + 2 * PAD}`}
          role="img"
          aria-label="Kurvenvorschau: x Fader-Position, y Ausgabe"
          onPointerMove={(ev) => {
            if (drag.current === null || !points) return;
            const [x, y] = toXY(ev as unknown as PointerEvent);
            setPoints(movePoint(points, drag.current, x, y));
          }}
          onPointerUp={() => (drag.current = null)}
          onPointerLeave={() => (drag.current = null)}
          onDblClick={(ev) => {
            if (!points) return;
            const [x] = toXY(ev as unknown as PointerEvent);
            setPoints(insertPoint(points, x));
          }}
        >
          {[0, 0.25, 0.5, 0.75, 1].map((v) => (
            <g key={v}>
              <line class="grid-line" x1={px(v)} x2={px(v)} y1={py(0)} y2={py(1)} />
              <line class="grid-line" y1={py(v)} y2={py(v)} x1={px(0)} x2={px(1)} />
            </g>
          ))}
          <path class="curve-line" d={path} />
          {points?.map((p, i) => (
            <circle
              key={i}
              class="pt"
              cx={px(p[0])}
              cy={py(p[1])}
              r={6}
              tabIndex={0}
              role="slider"
              aria-label={`Punkt ${i + 1}: x ${p[0]}, y ${p[1]}`}
              aria-valuenow={p[1]}
              onPointerDown={(ev) => {
                (ev.target as Element).setPointerCapture?.(ev.pointerId);
                drag.current = i;
              }}
              onKeyDown={(ev) => {
                const step = ev.shiftKey ? 0.05 : 0.01;
                let dx = 0, dy = 0;
                if (ev.key === 'ArrowLeft') dx = -step;
                else if (ev.key === 'ArrowRight') dx = step;
                else if (ev.key === 'ArrowUp') dy = step;
                else if (ev.key === 'ArrowDown') dy = -step;
                else if ((ev.key === 'Delete' || ev.key === 'Backspace') && i > 0 && i < points.length - 1) {
                  ev.preventDefault();
                  setPoints(points.filter((_, j) => j !== i));
                  return;
                } else return;
                ev.preventDefault();
                setPoints(movePoint(points, i, p[0] + dx, p[1] + dy));
              }}
            />
          ))}
        </svg>
        <div>
          {points ? (
            <>
              <p class="hint">Punkte ziehen oder mit Pfeiltasten bewegen, Doppelklick fügt einen Punkt ein, Entf entfernt ihn (nicht Anfang und Ende).</p>
              <table class="pts-table">
                <thead><tr><th>#</th><th>x</th><th>y</th><th /></tr></thead>
                <tbody>
                  {points.map((p, i) => (
                    <tr key={i}>
                      <td>{i + 1}</td>
                      {[0, 1].map((axis) => (
                        <td key={axis}>
                          <input
                            type="number" step="0.01" min="0" max="1"
                            aria-label={`Punkt ${i + 1} ${axis ? 'y' : 'x'}`}
                            value={p[axis]}
                            disabled={axis === 0 && (i === 0 || i === points.length - 1)}
                            onChange={(e) => {
                              const v = Number((e.target as HTMLInputElement).value);
                              setPoints(movePoint(points, i, axis ? p[0] : v, axis ? v : p[1]));
                            }}
                          />
                        </td>
                      ))}
                      <td>
                        {i > 0 && i < points.length - 1 && (
                          <button type="button" class="small" onClick={() => setPoints(points.filter((_, j) => j !== i))}>Entfernen</button>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <div class="row" style={{ marginTop: '8px' }}>
                <button type="button" class="small" onClick={() => setPoints(insertPoint(points, 0.5))}>Punkt hinzufügen</button>
              </div>
              {errs.length > 0 && <p class="hint" style={{ color: 'var(--err)' }}>{errs.join('. ')}</p>}
            </>
          ) : (
            <p class="hint">
              x: Fader-Position, y: Ausgabe. Bei 50 % Fader: {round(evalCurve(curve, 0.5) * 100, 1)} %.
            </p>
          )}
        </div>
      </div>
    </div>
  );
}
