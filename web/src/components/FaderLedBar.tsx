import type { FaderLed, FaderStyle, LedState } from '../api';
import { ledColours, LED_SEGMENTS, segments, styleIsMeter } from '../ledlogic';

interface Common {
  /** Position 0..1 (Balkenlaenge). */
  value: number;
  /** Hoehe in Pixeln (Standard 160). */
  height?: number;
  label?: string;
}
interface FromConfig extends Common {
  led: FaderLed;
  /** Slot-/Gruppenfarbe fuer leere Stuetzpunkte. */
  base?: string | null;
  /** Wert, aus dem im Modus "relativ" die Farbe entsteht (Standard: value). */
  colourValue?: number;
  state?: undefined;
}
interface FromState extends Common {
  state: LedState;
  led?: undefined;
}

/**
 * Senkrechte LED-Leiste aus 14 Segmenten (unten = niedrig), wie am Geraet:
 * leuchtet bis zur Position, Farben nach Stil. Nimmt entweder eine FaderLed-Konfiguration
 * oder die fertigen Snapshot-Werte (slots[].led).
 */
export function FaderLedBar(props: FromConfig | FromState) {
  let style: FaderStyle;
  let one: string;
  let two: string;
  if (props.state) {
    style = props.state.style;
    one = props.state.colour_one;
    two = props.state.colour_two;
  } else {
    style = props.led.style;
    const c = ledColours(props.led, props.base, props.colourValue ?? props.value);
    one = c.one;
    two = c.two;
  }
  const p = Math.min(1, Math.max(0, props.value));
  const segs = segments(style, one, two, p);
  const h = props.height ?? 160;
  const seg = Math.max(2, Math.floor((h - (LED_SEGMENTS - 1) * 2) / LED_SEGMENTS));
  const pct = Math.round(p * 100);
  return (
    <div
      class="led-bar"
      role="img"
      aria-label={`${props.label ?? 'LED-Leiste'}: ${pct} %${styleIsMeter(style) ? ', Hardware zeigt den GoXLR-Pegel' : ''}`}
      style={{ '--seg': `${seg}px` } as never}
    >
      {segs.map((s, i) => (
        <span key={i} class={`led-seg${s.lit ? ' lit' : ''}`} style={s.lit ? { background: s.color } : undefined} />
      ))}
    </div>
  );
}
