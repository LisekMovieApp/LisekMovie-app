/**
 * Faza 39 — Flappy Fox's obstacles, drawn properly: five families
 * (forest trunks, autumn trunks, snowy birches, faceted cave rock with gold
 * veins and crystals, festival gates of bamboo and lit paper), each in four
 * variants picked by the obstacle's `style` (from the game's seed, so the
 * same game always looks the same).
 *
 * Every piece is drawn once into an offscreen canvas at the screen's
 * resolution (crisp on HiDPI) and then only copied: a seamless shaft tile
 * repeated from the opening outwards (anchored to the opening, so a moving
 * obstacle carries its texture, nothing stretches), the two ends and the
 * foot on the ground. Only small live touches (leaves swaying, lantern
 * glow) are drawn per frame.
 *
 * Collision is the simulation's rectangle (`OBSTACLE_WIDTH` wide, from the
 * opening's edge outwards). The art always covers that whole rectangle;
 * everything irregular (splinters, roots, icicles, crystals, beams) only
 * sticks OUT of it, never into it. So a hit never happens in empty space,
 * and the sprite is a few pixels larger than the hitbox (forgiving).
 * Purely visual: the rules and the server's replay are untouched.
 */
import { OBSTACLE_WIDTH, FP } from './sim';

export type Family = 'forest' | 'autumn' | 'winter' | 'cave' | 'festival';
type Part = 'shaft' | 'capUp' | 'capDown' | 'base';

/** Hitbox width in world units. */
export const W = OBSTACLE_WIDTH / FP;
/** How far the art may reach out of the hitbox sideways / into the opening. */
export const PAD = 26;
export const CAP_OUT = 14;
/** The shaft's body: always at least the hitbox. */
export const BODY_LEFT = -2;
export const BODY_RIGHT = W + 2;
export const TILE = 192;
const CAP_IN = 8;
const BASE_H = 48;
const SW = W + PAD * 2;

/** The family of an obstacle: from the board's theme and the level (moving, wind). */
export function familyFor(theme: string, moving: boolean, wind: boolean, style: number): Family {
	const base: Family =
		theme === 'noc'
			? 'festival'
			: theme === 'zima'
				? 'winter'
				: theme === 'zlota_jesien'
					? 'autumn'
					: 'forest';
	if (wind && style % 2 === 0) return 'cave';
	if (moving && style % 4 === 3) return 'cave';
	return base;
}

/** A small seeded random source (mulberry32), floats in [0, 1). */
export function seeded(seed: number): () => number {
	let a = seed >>> 0;
	return () => {
		a = (a + 0x6d2b79f5) >>> 0;
		let t = a;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

const FAMILY_SEED: Record<Family, number> = {
	forest: 11,
	autumn: 23,
	winter: 37,
	cave: 51,
	festival: 73
};
export const variantSeed = (f: Family, v: number) => FAMILY_SEED[f] * 1000 + (v % 4) * 97 + 7;

interface Bark {
	light: string;
	mid: string;
	dark: string;
	crack: string;
	hi: string;
	wood: string;
	woodDark: string;
	moss: string;
	leaf: string[];
}

const BARK: Record<'forest' | 'autumn' | 'winter', Bark> = {
	forest: {
		light: '#8a6842',
		mid: '#5b3f27',
		dark: '#2b1c11',
		crack: '#170e07',
		hi: 'rgba(255,214,150,0.28)',
		wood: '#d2a46c',
		woodDark: '#8d6337',
		moss: '#5f7d32',
		leaf: ['#7fa34a', '#5f8a36', '#a3b955']
	},
	autumn: {
		light: '#95633b',
		mid: '#643b22',
		dark: '#30190d',
		crack: '#1b0d06',
		hi: 'rgba(255,190,120,0.3)',
		wood: '#d9a86a',
		woodDark: '#99602f',
		moss: '#7c7c2c',
		leaf: ['#e3a23a', '#c4552a', '#f2c64a']
	},
	winter: {
		light: '#f1ede5',
		mid: '#d2cbbf',
		dark: '#8a8378',
		crack: '#26221e',
		hi: 'rgba(255,255,255,0.45)',
		wood: '#efe3cc',
		woodDark: '#b9a789',
		moss: '#b8c9da',
		leaf: ['#ffffff', '#dbe8f5']
	}
};

type Ctx = CanvasRenderingContext2D;

/** Wobble of a body edge: periodic in the tile (seamless), always outwards. */
function edge(y: number, k: number, ph: number, amp: number): number {
	return amp * (0.5 + 0.5 * Math.sin((y / TILE) * Math.PI * 2 * k + ph));
}

function barkGradient(c: Ctx, b: Bark): CanvasGradient {
	const g = c.createLinearGradient(BODY_LEFT - 4, 0, BODY_RIGHT + 4, 0);
	g.addColorStop(0, b.light);
	g.addColorStop(0.35, b.mid);
	g.addColorStop(1, b.dark);
	return g;
}

/** Light from the upper left, shade on the right (over a clipped body). */
function shade(c: Ctx, top: number, h: number, strength = 0.5) {
	const g = c.createLinearGradient(BODY_LEFT - 4, 0, BODY_RIGHT + 4, 0);
	g.addColorStop(0, 'rgba(255,232,190,0.12)');
	g.addColorStop(0.2, 'rgba(255,232,190,0)');
	g.addColorStop(0.62, 'rgba(0,0,0,0)');
	g.addColorStop(1, `rgba(0,0,0,${strength})`);
	c.fillStyle = g;
	c.fillRect(-PAD, top, SW, h);
}

// ---- trunks (forest, autumn, winter birch) ----------------------------------

function trunkBody(c: Ctx, r: () => number): Path2D {
	const k1 = 1 + Math.floor(r() * 3);
	const k2 = 1 + Math.floor(r() * 3);
	const p1 = r() * 6;
	const p2 = r() * 6;
	const p = new Path2D();
	p.moveTo(BODY_LEFT, -2);
	for (let y = 0; y <= TILE; y += 8) p.lineTo(BODY_LEFT - edge(y, k1, p1, 2.2), y);
	p.lineTo(BODY_LEFT, TILE + 2);
	p.lineTo(BODY_RIGHT, TILE + 2);
	for (let y = TILE; y >= 0; y -= 8) p.lineTo(BODY_RIGHT + edge(y, k2, p2, 2.2), y);
	p.lineTo(BODY_RIGHT, -2);
	p.closePath();
	return p;
}

/** A vertical crack with a lit lip, drawn at y, y - TILE and y + TILE (seamless). */
function crack(
	c: Ctx,
	b: Bark,
	x0: number,
	y0: number,
	len: number,
	width: number,
	r: () => number
) {
	const pts: [number, number][] = [];
	const wave = r() * 6;
	for (let s = 0; s <= len; s += 7)
		pts.push([x0 + Math.sin(s * 0.09 + wave) * 1.8 + (r() - 0.5) * 1.4, s]);
	for (const shift of [-TILE, 0, TILE]) {
		c.beginPath();
		pts.forEach(([x, y], i) => (i ? c.lineTo(x, y0 + y + shift) : c.moveTo(x, y0 + y + shift)));
		c.strokeStyle = b.crack;
		c.globalAlpha = 0.85;
		c.lineWidth = width;
		c.lineCap = 'round';
		c.stroke();
		c.beginPath();
		pts.forEach(([x, y], i) =>
			i ? c.lineTo(x - width * 0.75, y0 + y + shift) : c.moveTo(x - width * 0.75, y0 + y + shift)
		);
		c.strokeStyle = b.hi;
		c.globalAlpha = 1;
		c.lineWidth = 1;
		c.stroke();
	}
}

function knot(c: Ctx, b: Bark, x: number, y: number, s: number) {
	for (const shift of [-TILE, 0, TILE]) {
		const yy = y + shift;
		c.strokeStyle = b.crack;
		c.globalAlpha = 0.5;
		c.lineWidth = 1.2;
		for (const d of [9, 13]) {
			c.beginPath();
			c.ellipse(x, yy, (d * s) / 1.6, d * s, 0, 0, Math.PI * 2);
			c.stroke();
		}
		c.globalAlpha = 1;
		c.fillStyle = b.crack;
		c.beginPath();
		c.ellipse(x, yy, 4.5 * s, 7 * s, 0, 0, Math.PI * 2);
		c.fill();
		c.fillStyle = b.woodDark;
		c.beginPath();
		c.ellipse(x - 0.8, yy - 0.8, 2.4 * s, 4 * s, 0, 0, Math.PI * 2);
		c.fill();
	}
}

function moss(c: Ctx, color: string, x: number, y: number, n: number, r: () => number) {
	for (const shift of [-TILE, 0, TILE]) {
		for (let i = 0; i < n; i++) {
			const a = r() * Math.PI * 2;
			const d = r() * 9;
			c.fillStyle = color;
			c.globalAlpha = 0.45 + r() * 0.4;
			c.beginPath();
			c.arc(
				x + Math.cos(a) * d * 0.6,
				y + shift + Math.sin(a) * d,
				1.3 + r() * 2.6,
				0,
				Math.PI * 2
			);
			c.fill();
		}
	}
	c.globalAlpha = 1;
}

/** Ivy climbing the trunk: a stem from top to bottom of the tile (it meets
 * itself across tiles) with leaves hugging the bark (they stick out a few
 * pixels at most, outside the hitbox). */
function ivy(c: Ctx, b: Bark, r: () => number) {
	const x0 = 10 + r() * (W - 20);
	const amp = 8 + r() * 10;
	const ph = r() * Math.PI * 2;
	const xAt = (y: number) => x0 + Math.sin((y / TILE) * Math.PI * 2 + ph) * amp;
	c.strokeStyle = 'rgba(52,64,26,0.95)';
	c.lineWidth = 1.6;
	c.beginPath();
	for (let y = 0; y <= TILE; y += 6) {
		if (y) c.lineTo(xAt(y), y);
		else c.moveTo(xAt(y), y);
	}
	c.stroke();
	for (let y = 4; y < TILE; y += 9 + r() * 7) {
		const x = xAt(y);
		const side = r() < 0.5 ? -1 : 1;
		const lx = Math.min(BODY_RIGHT + 2, Math.max(BODY_LEFT - 2, x + side * (3 + r() * 3)));
		const col = b.leaf[Math.floor(r() * b.leaf.length)];
		c.fillStyle = col;
		c.beginPath();
		c.ellipse(lx, y, 3.6 + r() * 1.6, 2.4, side * (0.5 + r() * 0.5), 0, Math.PI * 2);
		c.fill();
		c.fillStyle = 'rgba(0,0,0,0.25)';
		c.beginPath();
		c.ellipse(lx + side * 0.8, y + 0.8, 2.6, 1.2, side * 0.6, 0, Math.PI);
		c.fill();
	}
}

/** A sawn-off branch stub on one side (out of the hitbox by 5 px at most). */
function stub(c: Ctx, b: Bark, r: () => number) {
	const left = r() < 0.5;
	const y = 30 + r() * (TILE - 60);
	const x = left ? BODY_LEFT - 5 : BODY_RIGHT + 5;
	c.fillStyle = b.mid;
	c.beginPath();
	c.moveTo(left ? BODY_LEFT + 2 : BODY_RIGHT - 2, y - 7);
	c.lineTo(x, y - 5);
	c.lineTo(x, y + 4);
	c.lineTo(left ? BODY_LEFT + 2 : BODY_RIGHT - 2, y + 7);
	c.fill();
	c.fillStyle = b.wood;
	c.beginPath();
	c.ellipse(x, y - 0.5, 2, 4.5, 0, 0, Math.PI * 2);
	c.fill();
	c.strokeStyle = b.woodDark;
	c.lineWidth = 0.8;
	c.beginPath();
	c.ellipse(x, y - 0.5, 1, 2.4, 0, 0, Math.PI * 2);
	c.stroke();
}

function trunkShaft(c: Ctx, f: 'forest' | 'autumn' | 'winter', r: () => number) {
	const b = BARK[f];
	const body = trunkBody(c, r);
	c.fillStyle = barkGradient(c, b);
	c.fill(body);
	c.save();
	c.clip(body);
	if (f === 'winter') {
		// Birch: grey streaks, dark horizontal lenticels and patches.
		for (let i = 0; i < 26; i++) {
			const x = BODY_LEFT + r() * (BODY_RIGHT - BODY_LEFT);
			const y = r() * TILE;
			const w = 5 + r() * 20;
			for (const shift of [-TILE, 0, TILE]) {
				c.fillStyle = b.crack;
				c.globalAlpha = 0.55 + r() * 0.35;
				c.beginPath();
				c.ellipse(x, y + shift, w / 2, 0.9 + r() * 1.4, (r() - 0.5) * 0.15, 0, Math.PI * 2);
				c.fill();
			}
		}
		for (let i = 0; i < 3; i++) {
			const left = r() < 0.5;
			const y = r() * TILE;
			for (const shift of [-TILE, 0, TILE]) {
				c.fillStyle = '#3a342d';
				c.globalAlpha = 0.85;
				c.beginPath();
				c.ellipse(
					left ? BODY_LEFT + 4 : BODY_RIGHT - 4,
					y + shift,
					9 + r() * 6,
					5 + r() * 5,
					0,
					0,
					Math.PI * 2
				);
				c.fill();
			}
		}
		c.globalAlpha = 1;
		for (let i = 0; i < 18; i++) {
			c.strokeStyle = 'rgba(120,112,100,0.25)';
			c.lineWidth = 0.8;
			const y = r() * TILE;
			c.beginPath();
			c.moveTo(BODY_LEFT, y);
			c.lineTo(BODY_RIGHT, y + (r() - 0.5) * 3);
			c.stroke();
		}
	} else {
		// Fine vertical grain, then deep cracks with lit lips.
		for (let i = 0; i < 22; i++) {
			const x = BODY_LEFT + 2 + r() * (BODY_RIGHT - BODY_LEFT - 4);
			c.strokeStyle = r() < 0.5 ? 'rgba(0,0,0,0.18)' : 'rgba(255,220,170,0.07)';
			c.lineWidth = 0.8 + r();
			c.beginPath();
			c.moveTo(x, -4);
			c.bezierCurveTo(
				x + (r() - 0.5) * 4,
				TILE * 0.3,
				x + (r() - 0.5) * 4,
				TILE * 0.7,
				x,
				TILE + 4
			);
			c.stroke();
		}
		for (let i = 0; i < 9; i++)
			crack(c, b, 4 + r() * (W - 8), r() * TILE, 40 + r() * 110, 1.6 + r() * 1.8, r);
		if (r() < 0.8) knot(c, b, 14 + r() * (W - 28), r() * TILE, 0.8 + r() * 0.5);
		moss(c, b.moss, W - 6 - r() * 8, r() * TILE, 22, r);
		if (r() < 0.6) moss(c, b.moss, W - 4, r() * TILE, 14, r);
	}
	shade(c, -4, TILE + 8, f === 'winter' ? 0.42 : 0.55);
	c.restore();
	if (f !== 'winter') {
		ivy(c, b, r);
		stub(c, b, r);
	}
	// Rim light on the lit side, a dark line on the shaded side.
	c.save();
	c.clip(new Path2D(`M${-PAD} -4 H${W / 2} V${TILE + 4} H${-PAD} Z`));
	c.strokeStyle = b.hi;
	c.lineWidth = 1.6;
	c.stroke(body);
	c.restore();
	c.save();
	c.clip(new Path2D(`M${W / 2} -4 H${W + PAD} V${TILE + 4} H${W / 2} Z`));
	c.strokeStyle = 'rgba(0,0,0,0.6)';
	c.lineWidth = 1.6;
	c.stroke(body);
	c.restore();
}

/** The broken end of a trunk, the opening at y = 0, pointing up (-y). */
function trunkEnd(c: Ctx, f: 'forest' | 'autumn' | 'winter', r: () => number) {
	const b = BARK[f];
	// Splintered rim: peaks reach out into the opening, never below y = 0.
	const pts: [number, number][] = [[BODY_LEFT - 1, CAP_IN]];
	const n = 7;
	for (let i = 0; i <= n; i++) {
		const x = BODY_LEFT + ((BODY_RIGHT - BODY_LEFT) * i) / n;
		const peak = i % 2 === 0 ? -(4 + r() * (CAP_OUT - 6)) : -r() * 2;
		pts.push([x + (r() - 0.5) * 3, peak]);
	}
	pts.push([BODY_RIGHT + 1, CAP_IN]);
	const rim = new Path2D();
	pts.forEach(([x, y], i) => (i ? rim.lineTo(x, y) : rim.moveTo(x, y)));
	rim.closePath();
	c.fillStyle = barkGradient(c, b);
	c.fill(rim);
	c.save();
	c.clip(rim);
	// Pale inner wood showing inside the bark ring, with splinter lines.
	const inner = new Path2D();
	inner.moveTo(BODY_LEFT + 6, CAP_IN);
	for (const [x, y] of pts.slice(1, -1))
		inner.lineTo(Math.min(Math.max(x, BODY_LEFT + 6), BODY_RIGHT - 6), y + 3);
	inner.lineTo(BODY_RIGHT - 6, CAP_IN);
	inner.closePath();
	const wood = c.createLinearGradient(0, -CAP_OUT, 0, CAP_IN);
	wood.addColorStop(0, b.wood);
	wood.addColorStop(1, b.woodDark);
	c.fillStyle = wood;
	c.fill(inner);
	c.strokeStyle = 'rgba(60,35,15,0.45)';
	c.lineWidth = 1;
	for (let i = 0; i < 8; i++) {
		const x = BODY_LEFT + 8 + r() * (BODY_RIGHT - BODY_LEFT - 16);
		c.beginPath();
		c.moveTo(x, CAP_IN);
		c.lineTo(x + (r() - 0.5) * 3, -2 - r() * 8);
		c.stroke();
	}
	shade(c, -CAP_OUT - 2, CAP_OUT + CAP_IN + 4, 0.45);
	c.restore();
	c.strokeStyle = 'rgba(0,0,0,0.55)';
	c.lineWidth = 1.4;
	c.stroke(rim);
	if (f === 'winter') {
		// A cushion of snow on the break, drips down the sides.
		c.fillStyle = '#fbfdff';
		c.beginPath();
		c.moveTo(BODY_LEFT - 3, 2);
		for (let i = 0; i <= 8; i++) {
			const x = BODY_LEFT - 3 + ((BODY_RIGHT - BODY_LEFT + 6) * i) / 8;
			c.quadraticCurveTo(x - 4, -CAP_OUT + 1 + r() * 4, x, -CAP_OUT + 5 + r() * 3);
		}
		c.lineTo(BODY_RIGHT + 3, 2);
		c.quadraticCurveTo(W / 2, 6, BODY_LEFT - 3, 2);
		c.fill();
		c.fillStyle = 'rgba(160,190,220,0.45)';
		c.fillRect(BODY_LEFT, 0, BODY_RIGHT - BODY_LEFT, 2);
	}
}

/** Roots spreading into the ground (the ground line at y = 0). */
function trunkBase(c: Ctx, f: 'forest' | 'autumn' | 'winter', r: () => number) {
	const b = BARK[f];
	c.save();
	const p = new Path2D();
	p.moveTo(BODY_LEFT, -BASE_H);
	p.bezierCurveTo(BODY_LEFT, -BASE_H * 0.45, BODY_LEFT - 8, -12, BODY_LEFT - 20, 2);
	p.lineTo(BODY_LEFT - 24, 10);
	p.lineTo(BODY_RIGHT + 24, 10);
	p.lineTo(BODY_RIGHT + 20, 2);
	p.bezierCurveTo(BODY_RIGHT + 8, -12, BODY_RIGHT, -BASE_H * 0.45, BODY_RIGHT, -BASE_H);
	p.closePath();
	c.fillStyle = barkGradient(c, b);
	c.fill(p);
	// Root tendrils diving into the soil.
	const roots: [number, number, number][] = [
		[-6, -18, -1],
		[10, -10, -1],
		[W - 10, -10, 1],
		[W + 6, -18, 1]
	];
	for (const [x, y, dir] of roots) {
		const len = 12 + r() * 10;
		c.fillStyle = b.mid;
		c.beginPath();
		c.moveTo(x - 5, y);
		c.quadraticCurveTo(x + dir * len * 0.6, y + 4, x + dir * len, 8);
		c.lineTo(x + dir * (len - 6), 10);
		c.quadraticCurveTo(x + dir * len * 0.3, y + 10, x + 5, y + 2);
		c.closePath();
		c.fill();
	}
	c.save();
	c.clip(p);
	if (f !== 'winter') {
		for (let i = 0; i < 5; i++) {
			const x = 6 + r() * (W - 12);
			c.strokeStyle = b.crack;
			c.globalAlpha = 0.7;
			c.lineWidth = 1.6;
			c.beginPath();
			c.moveTo(x, -BASE_H);
			c.quadraticCurveTo(x + (x - W / 2) * 0.3, -BASE_H / 2, x + (x - W / 2) * 0.6, 6);
			c.stroke();
		}
		c.globalAlpha = 1;
		moss(c, b.moss, 4, -6, 18, r);
	}
	shade(c, -BASE_H, BASE_H + 12, 0.5);
	c.restore();
	// Fade in from the top: the flare grows out of the shaft without a seam.
	c.globalCompositeOperation = 'destination-in';
	const fade = c.createLinearGradient(0, -BASE_H, 0, -BASE_H + 26);
	fade.addColorStop(0, 'rgba(0,0,0,0)');
	fade.addColorStop(1, 'rgba(0,0,0,1)');
	c.fillStyle = fade;
	c.fillRect(-PAD, -BASE_H, SW, BASE_H + 12);
	c.restore();
	if (f === 'winter') {
		c.fillStyle = '#f4f8fc';
		c.beginPath();
		c.moveTo(BODY_LEFT - 26, 2);
		c.quadraticCurveTo(BODY_LEFT - 6, -14, W / 2, -8);
		c.quadraticCurveTo(BODY_RIGHT + 6, -14, BODY_RIGHT + 26, 2);
		c.closePath();
		c.fill();
	} else {
		// Leaf litter at the foot.
		for (let i = 0; i < 16; i++) {
			c.fillStyle = b.leaf[i % b.leaf.length];
			c.globalAlpha = 0.85;
			c.beginPath();
			c.ellipse(
				BODY_LEFT - 18 + r() * (W + 40),
				-1 - r() * 4,
				2.5 + r() * 2,
				1.3,
				r() * 3,
				0,
				Math.PI * 2
			);
			c.fill();
		}
		c.globalAlpha = 1;
	}
}

// ---- cave rock -------------------------------------------------------------

const ROCK_DARK = [47, 50, 60];
const ROCK_LIGHT = [128, 135, 152];
const mix = (t: number) =>
	`rgb(${ROCK_DARK.map((d, i) => Math.round(d + (ROCK_LIGHT[i] - d) * Math.min(1, Math.max(0, t)))).join(',')})`;

function crystal(c: Ctx, x: number, y: number, len: number, angle: number, wid: number) {
	c.save();
	c.translate(x, y);
	c.rotate(angle);
	const tip = -len;
	c.fillStyle = '#f6dc8a';
	c.beginPath();
	c.moveTo(-wid, 0);
	c.lineTo(-wid, tip + wid);
	c.lineTo(0, tip);
	c.lineTo(0, 0);
	c.fill();
	c.fillStyle = '#b8861f';
	c.beginPath();
	c.moveTo(0, 0);
	c.lineTo(0, tip);
	c.lineTo(wid, tip + wid);
	c.lineTo(wid, 0);
	c.fill();
	c.strokeStyle = 'rgba(255,255,255,0.7)';
	c.lineWidth = 0.8;
	c.beginPath();
	c.moveTo(-wid * 0.5, -2);
	c.lineTo(-wid * 0.5, tip + wid * 1.2);
	c.stroke();
	c.restore();
}

function caveShaft(c: Ctx, r: () => number) {
	const cols = 4;
	const rows = 8;
	// A grid of jittered vertices; the first row repeats as the last (seamless).
	const vx: number[][] = [];
	const vy: number[][] = [];
	for (let j = 0; j <= rows; j++) {
		vx.push([]);
		vy.push([]);
		for (let i = 0; i <= cols; i++) {
			const edgeCol = i === 0 || i === cols;
			const x =
				BODY_LEFT + ((BODY_RIGHT - BODY_LEFT) * i) / cols + (edgeCol ? 0 : (r() - 0.5) * 10);
			const y = (TILE * j) / rows + (j === 0 || j === rows ? 0 : (r() - 0.5) * 14);
			vx[j].push(j === rows ? vx[0][i] : x);
			vy[j].push(y);
		}
	}
	// Outward ledges on both sides (stepped rock), seamless.
	const body = new Path2D();
	body.moveTo(BODY_LEFT, -2);
	for (let j = 0; j <= rows; j++)
		body.lineTo(BODY_LEFT - (j % rows === 0 ? 1 : 1 + r() * 4), (TILE * j) / rows);
	body.lineTo(BODY_LEFT, TILE + 2);
	body.lineTo(BODY_RIGHT, TILE + 2);
	for (let j = rows; j >= 0; j--)
		body.lineTo(BODY_RIGHT + (j % rows === 0 ? 1 : 1 + r() * 4), (TILE * j) / rows);
	body.lineTo(BODY_RIGHT, -2);
	body.closePath();
	c.fillStyle = mix(0.35);
	c.fill(body);
	c.save();
	c.clip(body);
	for (let j = 0; j < rows; j++)
		for (let i = 0; i < cols; i++) {
			const light = 0.62 - (i / cols) * 0.45;
			for (const [a, bb, cc] of [
				[
					[i, j],
					[i + 1, j],
					[i, j + 1]
				],
				[
					[i + 1, j],
					[i + 1, j + 1],
					[i, j + 1]
				]
			] as [number, number][][]) {
				c.fillStyle = mix(light + (r() - 0.5) * 0.3);
				c.beginPath();
				c.moveTo(vx[a[1]][a[0]] - (a[0] === 0 ? 6 : a[0] === cols ? -6 : 0), vy[a[1]][a[0]]);
				c.lineTo(vx[bb[1]][bb[0]] - (bb[0] === 0 ? 6 : bb[0] === cols ? -6 : 0), vy[bb[1]][bb[0]]);
				c.lineTo(vx[cc[1]][cc[0]] - (cc[0] === 0 ? 6 : cc[0] === cols ? -6 : 0), vy[cc[1]][cc[0]]);
				c.closePath();
				c.fill();
				c.strokeStyle = 'rgba(0,0,0,0.28)';
				c.lineWidth = 0.9;
				c.stroke();
			}
		}
	// Gold veins.
	for (let v = 0; v < 2; v++) {
		let x = 8 + r() * (W - 16);
		const y0 = r() * TILE;
		const segs: [number, number][] = [];
		for (let s = 0; s < 9; s++) {
			segs.push([x, y0 + s * 13]);
			x = Math.min(W - 4, Math.max(4, x + (r() - 0.5) * 16));
		}
		for (const shift of [-TILE, 0, TILE]) {
			c.strokeStyle = 'rgba(217,169,58,0.35)';
			c.lineWidth = 4;
			c.beginPath();
			segs.forEach(([sx, sy], k) => (k ? c.lineTo(sx, sy + shift) : c.moveTo(sx, sy + shift)));
			c.stroke();
			c.strokeStyle = '#e8bb4a';
			c.lineWidth = 1.4;
			c.stroke();
		}
	}
	shade(c, -4, TILE + 8, 0.45);
	// A cluster of gold crystals grown into the rock (inside the hitbox).
	const cy = 40 + r() * (TILE - 80);
	const cx = 22 + r() * (W - 44);
	c.save();
	c.shadowColor = 'rgba(255,200,90,0.8)';
	c.shadowBlur = 8;
	crystal(c, cx, cy + 10, 22, -0.45, 4.4);
	crystal(c, cx + 6, cy + 12, 26, 0.12, 5);
	crystal(c, cx + 13, cy + 10, 17, 0.6, 3.8);
	crystal(c, cx - 7, cy + 12, 13, -1.0, 3.2);
	c.restore();
	c.restore();
	c.strokeStyle = 'rgba(0,0,0,0.6)';
	c.lineWidth = 1.5;
	c.stroke(body);
}

function caveEnd(c: Ctx, r: () => number) {
	// Faceted teeth reaching into the opening; the base row covers y = 0.
	const teeth = 3 + Math.floor(r() * 2);
	const step = (BODY_RIGHT - BODY_LEFT) / teeth;
	for (let i = 0; i < teeth; i++) {
		const x0 = BODY_LEFT + step * i;
		const x1 = x0 + step;
		const tipX = x0 + step * (0.3 + r() * 0.4);
		const tipY = -(7 + r() * (CAP_OUT - 7));
		c.fillStyle = mix(0.6 - (i / teeth) * 0.35);
		c.beginPath();
		c.moveTo(x0, CAP_IN);
		c.lineTo(x0, 0);
		c.lineTo(tipX, tipY);
		c.lineTo(tipX, CAP_IN);
		c.fill();
		c.fillStyle = mix(0.3 - (i / teeth) * 0.2);
		c.beginPath();
		c.moveTo(tipX, CAP_IN);
		c.lineTo(tipX, tipY);
		c.lineTo(x1, 0);
		c.lineTo(x1, CAP_IN);
		c.fill();
	}
	c.strokeStyle = 'rgba(0,0,0,0.5)';
	c.lineWidth = 1.2;
	c.strokeRect(BODY_LEFT, 0, BODY_RIGHT - BODY_LEFT, 0.01);
}

function caveBase(c: Ctx, r: () => number) {
	for (let i = 0; i < 6; i++) {
		const x = BODY_LEFT - 22 + r() * (W + 44);
		const s = 6 + r() * 9;
		c.fillStyle = mix(0.25 + r() * 0.35);
		c.beginPath();
		c.moveTo(x - s, 6);
		c.lineTo(x - s * 0.6, -s * 0.7);
		c.lineTo(x + s * 0.3, -s);
		c.lineTo(x + s, 6);
		c.closePath();
		c.fill();
		c.strokeStyle = 'rgba(0,0,0,0.4)';
		c.lineWidth = 1;
		c.stroke();
	}
}

// ---- festival gate ---------------------------------------------------------

const POLE = 13;

function bamboo(c: Ctx, x: number, w: number, r: () => number) {
	const g = c.createLinearGradient(x, 0, x + w, 0);
	g.addColorStop(0, '#d8c66a');
	g.addColorStop(0.4, '#a89236');
	g.addColorStop(1, '#4e4214');
	c.fillStyle = g;
	c.fillRect(x, -4, w, TILE + 8);
	const off = r() * 20;
	for (let y = off; y < TILE + 48; y += 48) {
		for (const shift of [0, -TILE]) {
			const yy = (y % TILE) + shift + (y >= TILE ? 0 : 0);
			c.fillStyle = '#3e3410';
			c.fillRect(x - 0.5, yy - 1.5, w + 1, 3);
			c.fillStyle = 'rgba(255,240,170,0.55)';
			c.fillRect(x, yy + 1.5, w, 1);
		}
	}
}

function festivalShaft(c: Ctx, r: () => number) {
	// Paper between the poles: warm, with a dark lattice.
	const paper = c.createLinearGradient(0, 0, 0, TILE);
	paper.addColorStop(0, '#f0cf88');
	paper.addColorStop(0.5, '#e7b968');
	paper.addColorStop(1, '#f0cf88');
	c.fillStyle = paper;
	c.fillRect(BODY_LEFT + POLE - 1, -4, BODY_RIGHT - BODY_LEFT - POLE * 2 + 2, TILE + 8);
	// A painted lantern in the middle of each tile.
	const ly = TILE / 2;
	const lx = W / 2;
	const glow = c.createRadialGradient(lx, ly, 2, lx, ly, 26);
	glow.addColorStop(0, 'rgba(255,170,70,0.75)');
	glow.addColorStop(1, 'rgba(255,170,70,0)');
	c.fillStyle = glow;
	c.fillRect(lx - 26, ly - 26, 52, 52);
	c.fillStyle = '#b8321c';
	c.beginPath();
	c.ellipse(lx, ly, 11, 13, 0, 0, Math.PI * 2);
	c.fill();
	c.strokeStyle = '#e8bb4a';
	c.lineWidth = 1.3;
	c.stroke();
	for (const dx of [-5, 0, 5]) {
		c.beginPath();
		c.ellipse(lx + dx * 0.4, ly, Math.abs(dx) + 1.5, 13, 0, 0, Math.PI * 2);
		c.strokeStyle = 'rgba(80,20,10,0.5)';
		c.lineWidth = 0.8;
		c.stroke();
	}
	c.fillStyle = '#3a1a10';
	c.fillRect(lx - 5, ly - 16, 10, 3);
	c.fillRect(lx - 5, ly + 13, 10, 3);
	// Lattice (aligned to the tile, so it repeats without a seam).
	c.strokeStyle = '#3a1a10';
	c.lineWidth = 1.6;
	for (let y = 0; y <= TILE; y += 24) {
		c.beginPath();
		c.moveTo(BODY_LEFT + POLE, y);
		c.lineTo(BODY_RIGHT - POLE, y);
		c.stroke();
	}
	for (let x = BODY_LEFT + POLE + 12; x < BODY_RIGHT - POLE; x += 12) {
		c.beginPath();
		c.moveTo(x, -4);
		c.lineTo(x, TILE + 4);
		c.stroke();
	}
	bamboo(c, BODY_LEFT - 1, POLE, r);
	bamboo(c, BODY_RIGHT - POLE + 1, POLE, r);
	c.strokeStyle = 'rgba(0,0,0,0.55)';
	c.lineWidth = 1.4;
	c.strokeRect(BODY_LEFT - 1, -4, BODY_RIGHT - BODY_LEFT + 2, TILE + 8);
}

function festivalEnd(c: Ctx, r: () => number) {
	// A lacquered beam whose ends sweep up (out into the opening).
	const lip = 8 + r() * 4;
	c.fillStyle = '#4a120a';
	c.fillRect(BODY_LEFT - 2, 2, BODY_RIGHT - BODY_LEFT + 4, CAP_IN);
	const beam = new Path2D();
	beam.moveTo(BODY_LEFT - lip, -CAP_OUT + 2);
	beam.quadraticCurveTo(W / 2, -2, BODY_RIGHT + lip, -CAP_OUT + 2);
	beam.lineTo(BODY_RIGHT + lip - 4, -CAP_OUT + 8);
	beam.quadraticCurveTo(W / 2, 4, BODY_LEFT - lip + 4, -CAP_OUT + 8);
	beam.closePath();
	const g = c.createLinearGradient(0, -CAP_OUT, 0, 6);
	g.addColorStop(0, '#d0503a');
	g.addColorStop(0.5, '#9a2a18');
	g.addColorStop(1, '#5a160c');
	c.fillStyle = g;
	c.fill(beam);
	c.fillStyle = '#9a2a18';
	c.fillRect(BODY_LEFT - 3, -2, BODY_RIGHT - BODY_LEFT + 6, 7);
	c.fillStyle = '#e8bb4a';
	c.fillRect(BODY_LEFT - lip + 2, -CAP_OUT + 2, 4, 5);
	c.fillRect(BODY_RIGHT + lip - 6, -CAP_OUT + 2, 4, 5);
	c.fillRect(BODY_LEFT - 3, 4, BODY_RIGHT - BODY_LEFT + 6, 1.4);
	c.strokeStyle = 'rgba(0,0,0,0.5)';
	c.lineWidth = 1.2;
	c.stroke(beam);
}

function festivalBase(c: Ctx) {
	const g = c.createLinearGradient(0, -16, 0, 8);
	g.addColorStop(0, '#6a6a74');
	g.addColorStop(1, '#34343c');
	c.fillStyle = g;
	c.beginPath();
	c.moveTo(BODY_LEFT - 10, 8);
	c.lineTo(BODY_LEFT - 6, -16);
	c.lineTo(BODY_RIGHT + 6, -16);
	c.lineTo(BODY_RIGHT + 10, 8);
	c.closePath();
	c.fill();
	c.fillStyle = 'rgba(255,255,255,0.12)';
	c.fillRect(BODY_LEFT - 6, -16, BODY_RIGHT - BODY_LEFT + 12, 2);
}

// ---- the cache and the drawing -----------------------------------------------

function build(f: Family, variant: number, part: Part, res: number): HTMLCanvasElement {
	const h = part === 'shaft' ? TILE : part === 'base' ? BASE_H + 12 : CAP_OUT + CAP_IN;
	const top = part === 'shaft' ? 0 : part === 'base' ? -BASE_H : -CAP_OUT;
	const canvas = document.createElement('canvas');
	canvas.width = Math.ceil(SW * res);
	canvas.height = Math.ceil(h * res);
	const c = canvas.getContext('2d')!;
	c.scale(res, res);
	c.translate(PAD, -top);
	const r = seeded(variantSeed(f, variant) + (part === 'shaft' ? 0 : part === 'base' ? 3 : 1));
	if (f === 'cave') {
		if (part === 'shaft') caveShaft(c, r);
		else if (part === 'base') caveBase(c, r);
		else caveEnd(c, r);
	} else if (f === 'festival') {
		if (part === 'shaft') festivalShaft(c, r);
		else if (part === 'base') festivalBase(c);
		else festivalEnd(c, r);
	} else {
		if (part === 'shaft') trunkShaft(c, f, r);
		else if (part === 'base') trunkBase(c, f, r);
		else trunkEnd(c, f, r);
	}
	return canvas;
}

export class ObstacleArt {
	#cache = new Map<string, HTMLCanvasElement>();
	#res = 0;

	/** Pixels per world unit; the sprites are redrawn when it changes. */
	setResolution(res: number): void {
		const r = Math.max(0.5, Math.round(res * 4) / 4);
		if (r !== this.#res) {
			this.#cache.clear();
			this.#res = r;
		}
	}

	#sprite(f: Family, v: number, part: Part): HTMLCanvasElement {
		const key = `${f}:${v % 4}:${part}`;
		let s = this.#cache.get(key);
		if (!s) {
			s = build(f, v % 4, part, this.#res || 1);
			this.#cache.set(key, s);
		}
		return s;
	}

	/**
	 * One obstacle at world x (its hitbox's left edge), the opening between
	 * `gapTop` and `gapBottom`, the ground at `groundY`.
	 */
	draw(
		ctx: Ctx,
		f: Family,
		variant: number,
		x: number,
		gapTop: number,
		gapBottom: number,
		groundY: number,
		now: number,
		live: boolean,
		leaves: string[]
	): void {
		const shaft = this.#sprite(f, variant, 'shaft');
		// The upper piece: tiles from the opening up (the texture moves with it).
		ctx.save();
		ctx.beginPath();
		ctx.rect(x - PAD, -100, SW, gapTop + 100);
		ctx.clip();
		for (let y = gapTop - TILE; y > -100 - TILE; y -= TILE)
			ctx.drawImage(shaft, x - PAD, y, SW, TILE);
		ctx.restore();
		// The lower piece: tiles from the opening down to the ground.
		ctx.save();
		ctx.beginPath();
		ctx.rect(x - PAD, gapBottom, SW, groundY - gapBottom + 20);
		ctx.clip();
		for (let y = gapBottom; y < groundY + 20; y += TILE) ctx.drawImage(shaft, x - PAD, y, SW, TILE);
		ctx.restore();
		const base = this.#sprite(f, variant, 'base');
		ctx.drawImage(base, x - PAD, groundY - BASE_H, SW, BASE_H + 12);
		// The ends: the lower one faces up, the upper one is the same art flipped.
		const end = this.#sprite(f, variant + 1, 'capUp');
		ctx.drawImage(end, x - PAD, gapBottom - CAP_OUT, SW, CAP_OUT + CAP_IN);
		const top = this.#sprite(f, variant + 2, 'capDown');
		ctx.save();
		ctx.translate(0, gapTop);
		ctx.scale(1, -1);
		ctx.drawImage(top, x - PAD, -CAP_OUT, SW, CAP_OUT + CAP_IN);
		ctx.restore();
		if (!live) return;
		const t = now * 0.0015 + x * 0.013;
		if (f === 'forest' || f === 'autumn') {
			// A twig with leaves on the stump, swaying (only for the eye).
			const bx = x + (variant % 2 ? W - 12 : 12);
			const sway = Math.sin(t) * 0.18;
			ctx.save();
			ctx.translate(bx, gapBottom - 2);
			ctx.rotate(sway + (variant % 2 ? 0.35 : -0.35));
			ctx.strokeStyle = '#4a321e';
			ctx.lineWidth = 1.8;
			ctx.beginPath();
			ctx.moveTo(0, 2);
			ctx.lineTo(0, -12);
			ctx.stroke();
			for (let i = 0; i < 4; i++) {
				ctx.fillStyle = leaves[i % leaves.length];
				ctx.beginPath();
				ctx.ellipse(i % 2 ? 4 : -4, -5 - i * 2.4, 4, 2, i % 2 ? 0.6 : -0.6, 0, Math.PI * 2);
				ctx.fill();
			}
			ctx.restore();
			// Hanging roots under the upper piece, swaying a little.
			ctx.strokeStyle = 'rgba(60,40,22,0.9)';
			ctx.lineWidth = 1.3;
			for (let i = 0; i < 3; i++) {
				const rx = x + 14 + i * 20 + (variant % 3) * 3;
				const len = 7 + ((variant + i) % 3) * 2;
				ctx.beginPath();
				ctx.moveTo(rx, gapTop - 2);
				ctx.quadraticCurveTo(
					rx + Math.sin(t + i) * 3,
					gapTop + len * 0.6,
					rx + Math.sin(t + i) * 2,
					gapTop + len
				);
				ctx.stroke();
			}
		} else if (f === 'winter') {
			// Icicles under the upper piece (short: out of the hitbox, into the opening).
			ctx.fillStyle = 'rgba(220,238,255,0.95)';
			for (let i = 0; i < 6; i++) {
				const ix = x + 4 + i * 12.5;
				const len = 5 + ((variant * 7 + i * 5) % 8);
				ctx.beginPath();
				ctx.moveTo(ix - 3, gapTop - 1);
				ctx.lineTo(ix + 3, gapTop - 1);
				ctx.lineTo(ix, gapTop + len);
				ctx.closePath();
				ctx.fill();
			}
		} else if (f === 'festival') {
			// The lanterns breathe.
			const a = 0.18 + 0.12 * Math.sin(t * 2.4);
			for (const anchor of [gapTop - TILE / 2, gapBottom + TILE / 2]) {
				const glow = ctx.createRadialGradient(x + W / 2, anchor, 2, x + W / 2, anchor, 40);
				glow.addColorStop(0, `rgba(255,190,90,${a})`);
				glow.addColorStop(1, 'rgba(255,190,90,0)');
				ctx.fillStyle = glow;
				ctx.fillRect(x + W / 2 - 40, anchor - 40, 80, 80);
			}
			// Tassels hanging from the upper beam.
			ctx.strokeStyle = '#e8bb4a';
			ctx.lineWidth = 1.2;
			for (const tx of [x - 4, x + W + 4]) {
				const sw = Math.sin(t * 1.6 + tx) * 2;
				ctx.beginPath();
				ctx.moveTo(tx, gapTop + 4);
				ctx.lineTo(tx + sw, gapTop + 12);
				ctx.stroke();
				ctx.fillStyle = '#c8432a';
				ctx.beginPath();
				ctx.arc(tx + sw, gapTop + 13, 2.2, 0, Math.PI * 2);
				ctx.fill();
			}
		}
	}
}
