// Erzeugt die einfachen PNG-Icons (drei Fader) ohne externe Abhaengigkeiten.
import { deflateSync } from "node:zlib";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

const crcTable = new Uint32Array(256).map((_, n) => {
	let c = n;
	for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
	return c >>> 0;
});
const crc = (b) => {
	let c = 0xffffffff;
	for (const x of b) c = crcTable[(c ^ x) & 255] ^ (c >>> 8);
	return (c ^ 0xffffffff) >>> 0;
};
function chunk(type, data) {
	const len = Buffer.alloc(4);
	len.writeUInt32BE(data.length);
	const td = Buffer.concat([Buffer.from(type), data]);
	const c = Buffer.alloc(4);
	c.writeUInt32BE(crc(td));
	return Buffer.concat([len, td, c]);
}
function png(size, bg, fg, accent) {
	const raw = Buffer.alloc((size * 4 + 1) * size);
	const s = size;
	const rects = [];
	for (let i = 0; i < 3; i++) {
		const cx = s * (0.25 + i * 0.25);
		rects.push({ x0: cx - s * 0.03, x1: cx + s * 0.03, y0: s * 0.15, y1: s * 0.85, c: fg });
		const ky = s * [0.55, 0.3, 0.45][i];
		rects.push({ x0: cx - s * 0.09, x1: cx + s * 0.09, y0: ky - s * 0.06, y1: ky + s * 0.06, c: accent });
	}
	for (let y = 0; y < s; y++) {
		raw[y * (s * 4 + 1)] = 0;
		for (let x = 0; x < s; x++) {
			let px = bg;
			for (const r of rects) if (x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1) px = r.c;
			const o = y * (s * 4 + 1) + 1 + x * 4;
			raw[o] = px[0];
			raw[o + 1] = px[1];
			raw[o + 2] = px[2];
			raw[o + 3] = px[3];
		}
	}
	const ihdr = Buffer.alloc(13);
	ihdr.writeUInt32BE(s, 0);
	ihdr.writeUInt32BE(s, 4);
	ihdr[8] = 8;
	ihdr[9] = 6;
	return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

const root = "com.goxlr-bridge.streamdeck.sdPlugin/imgs";
const clear = [0, 0, 0, 0];
const white = [255, 255, 255, 255];
const dark = [31, 36, 48, 255];
const grey = [120, 130, 150, 255];
const blue = [59, 130, 246, 255];
const jobs = [
	[`${root}/actions/action/icon`, 20, clear, white, white],
	[`${root}/actions/action/key`, 72, dark, grey, blue],
	[`${root}/plugin/category-icon`, 28, clear, white, white],
	[`${root}/plugin/marketplace`, 288, dark, grey, blue]
];
for (const [base, size, bg, fg, ac] of jobs) {
	mkdirSync(dirname(base), { recursive: true });
	writeFileSync(`${base}.png`, png(size, bg, fg, ac));
	writeFileSync(`${base}@2x.png`, png(size * 2, bg, fg, ac));
}
console.log("Icons erzeugt");
