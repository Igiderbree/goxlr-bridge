// Lage der Bedienelemente im GoXLR-Schema (Seiten Tasten & Encoder und Farben).
export interface Item {
  name: string;
  label: string;
  title: string;
  x: number;
  y: number;
  w: number;
  h: number;
  round?: boolean;
}

export const items: Item[] = [];
export const labels: { text: string; x: number; y: number }[] = [];
export const tracks: { x: number }[] = [];
const rect = (name: string, label: string, title: string, x: number, y: number, w: number, h: number) =>
  items.push({ name, label, title, x, y, w, h });

for (let i = 0; i < 4; i++) {
  const cx = 56 + i * 80;
  tracks.push({ x: cx - 10 });
  labels.push({ text: `Fader ${i + 1}`, x: cx, y: 22 });
  rect(`Fader${i + 1}Mute`, `Mute ${i + 1}`, `Fader ${i + 1}: Mute-Taste`, cx - 28, 204, 56, 30);
}
rect('MicrophoneMute', 'Cough', 'Cough (Mikrofon stumm)', 28, 270, 124, 32);
rect('Bleep', 'Bleep', 'Bleep', 168, 270, 124, 32);
labels.push({ text: 'Effekt', x: 410, y: 132 });
for (let i = 0; i < 6; i++) rect(`EffectSelect${i + 1}`, String(i + 1), `Effekt-Taste ${i + 1}`, 400 + i * 56, 142, 48, 30);
for (const [i, [n, l]] of ([['EffectFx', 'Fx'], ['EffectMegaphone', 'Megaphone'], ['EffectRobot', 'Robot'], ['EffectHardTune', 'HardTune']] as const).entries())
  rect(n, l, `Effekt ${l}`, 400 + i * 84, 182, 78, 30);
labels.push({ text: 'Sampler', x: 410, y: 252 });
for (const [i, l] of (['A', 'B', 'C'] as const).entries()) rect(`SamplerSelect${l}`, l, `Sampler-Bank ${l}`, 400 + i * 56, 262, 48, 30);
const pads = [['SamplerTopLeft', 'Oben links'], ['SamplerTopRight', 'Oben rechts'], ['SamplerBottomLeft', 'Unten links'], ['SamplerBottomRight', 'Unten rechts']] as const;
pads.forEach(([n, l], i) => rect(n, l, `Sampler-Pad ${l}`, 400 + (i % 2) * 88, 306 + Math.floor(i / 2) * 40, 80, 32));
rect('SamplerClear', 'Clear', 'Sampler Clear', 588, 306, 80, 32);

export const ENCODERS = ['Pitch', 'Gender', 'Reverb', 'Echo'];
export const encX = (i: number) => 424 + i * 84;
