/**
 * Faza 38 — Flappy Fox, the picture: a forest at the time of day the score
 * has reached (day, dusk, night, dawn), three parallax layers, our own
 * obstacles (trunks with branches, rock teeth, lantern gates, log piles),
 * feathers and power-ups, the fox with its balloon, particles and shake.
 * Everything is drawn in world units (600 high) scaled to the canvas.
 */
import { drawFlyingFox } from '../engine/fox';
import { GOLD, palette, skin, theme, type Theme } from '../engine/look';
import { Particles, Shake } from '../engine/particles';
import { lerp } from '../engine/canvas';
import { FOX_X, FP, GROUND, OBSTACLE_WIDTH, type Flappy } from './sim';

const H = 600;
const GROUND_Y = GROUND / FP;

export interface FlappyView {
	skin: string;
	theme: string;
	colorblind: boolean;
	reduced: boolean;
	/** Title screen: the fox hovers, no obstacles. */
	title: boolean;
}

/** Sky colours at a point of the day cycle (0 day → 1 dusk → 2 night → 3 dawn). */
function skyAt(th: Theme, phase: number): [string, string] {
	if (th.night) return th.sky;
	const day = th.sky;
	const stops: [string, string][] = [
		day,
		['#3a2440', '#d9824a'],
		['#05070f', '#1a2342'],
		['#2a3150', '#d99a6a']
	];
	const i = Math.floor(phase) % 4;
	return stops[i];
}

function hill(x: number, seed: number, amp: number): number {
	return (
		Math.sin(x * 0.004 + seed) * amp +
		Math.sin(x * 0.011 + seed * 2.1) * amp * 0.45 +
		Math.sin(x * 0.027 + seed * 3.7) * amp * 0.18
	);
}

export class FlappyRenderer {
	particles = new Particles(180);
	shake = new Shake();
	stars: [number, number, number][] = [];
	#kick = 0;
	#flash = 0;

	constructor() {
		for (let i = 0; i < 70; i++)
			this.stars.push([Math.random() * 2000, Math.random() * 330, Math.random()]);
	}

	/** Effects of the last step (from `Flappy.events`). */
	effects(g: Flappy, flapped: boolean): void {
		const foxY = g.y / FP;
		const ev = g.events;
		if (flapped) {
			this.#kick = 1;
			this.particles.emit(FOX_X / FP - 14, foxY + 10, 5, {
				color: 'rgba(255,255,255,0.7)',
				speed: 1.6,
				angle: Math.PI * 0.75,
				spread: 1.2,
				size: 3,
				life: 22
			});
		}
		if (ev.coin)
			this.particles.emit(FOX_X / FP + 10, foxY, 10, {
				color: GOLD,
				speed: 2.5,
				size: 2.4,
				life: 28,
				shape: 2
			});
		if (ev.power)
			this.particles.emit(FOX_X / FP, foxY, 18, {
				color: '#ffffff',
				speed: 3,
				size: 2.5,
				life: 34
			});
		if (ev.nearMiss) this.#flash = 0.5;
		if (ev.shieldBroke) {
			this.shake.kick(10);
			this.particles.emit(FOX_X / FP, foxY, 22, {
				color: '#8fd3ff',
				speed: 3.5,
				size: 3,
				life: 30,
				shape: 1
			});
		}
		if (!g.alive) {
			this.shake.kick(16);
			this.#flash = 1;
			this.particles.emit(FOX_X / FP, foxY, 26, {
				color: '#e2763a',
				speed: 4,
				size: 3,
				life: 45,
				gravity: 0.15,
				shape: 2
			});
			this.particles.emit(FOX_X / FP, foxY, 14, { color: '#ffffff', speed: 3, size: 2, life: 30 });
		}
	}

	step(): void {
		this.particles.step();
		this.shake.step();
		this.#kick *= 0.85;
		this.#flash *= 0.9;
	}

	draw(
		ctx: CanvasRenderingContext2D,
		cw: number,
		ch: number,
		g: Flappy,
		alpha: number,
		now: number,
		v: FlappyView
	): void {
		const th = theme(v.theme);
		const pal = palette(v.colorblind);
		this.shake.enabled = !v.reduced;
		this.particles.enabled = !v.reduced || this.particles.enabled;
		const scale = ch / H;
		const viewW = cw / scale;
		// The fox sits about a third in on narrow screens, at 180 on wide ones.
		const foxScreen = Math.min(FOX_X / FP, viewW * 0.3);
		const camX = FOX_X / FP - foxScreen;
		const dist = lerp(g.prevDistance, g.distance, alpha) / FP;
		const [sx, sy] = this.shake.offset();

		ctx.setTransform(scale, 0, 0, scale, sx * scale, sy * scale);

		// Sky and the time of day.
		const phase = v.title ? 0 : Math.min(g.passed / 18, 3.99);
		const [top, bottom] = skyAt(th, phase);
		const grad = ctx.createLinearGradient(0, 0, 0, H);
		grad.addColorStop(0, top);
		grad.addColorStop(1, bottom);
		ctx.fillStyle = grad;
		ctx.fillRect(-20, -20, viewW + 40, H + 40);
		const night = th.night || (phase >= 1.6 && phase < 3.2);
		if (night) {
			for (const [x, y, b] of this.stars) {
				const tw = 0.5 + 0.5 * Math.sin(now * 0.002 + b * 9);
				ctx.fillStyle = `rgba(255,255,240,${0.25 + 0.6 * tw * b})`;
				ctx.fillRect((((x - dist * 0.02) % (viewW + 20)) + viewW + 20) % (viewW + 20), y, 1.6, 1.6);
			}
			ctx.fillStyle = '#f4ecd2';
			ctx.beginPath();
			ctx.arc(viewW * 0.78, 90, 26, 0, Math.PI * 2);
			ctx.fill();
			ctx.fillStyle = top;
			ctx.beginPath();
			ctx.arc(viewW * 0.78 + 10, 84, 22, 0, Math.PI * 2);
			ctx.fill();
		} else {
			const sunY = 110 + phase * 120;
			const sun = ctx.createRadialGradient(viewW * 0.75, sunY, 4, viewW * 0.75, sunY, 70);
			sun.addColorStop(0, 'rgba(255,236,180,0.95)');
			sun.addColorStop(0.25, 'rgba(255,214,140,0.5)');
			sun.addColorStop(1, 'rgba(255,200,120,0)');
			ctx.fillStyle = sun;
			ctx.fillRect(viewW * 0.75 - 70, sunY - 70, 140, 140);
		}

		// Parallax: far mountains, hills, the tree line.
		const layers: [number, string, number, number, number][] = [
			[0.08, th.far, 330, 70, 1.3],
			[0.25, th.mid, 410, 45, 4.2],
			[0.5, th.near, 470, 30, 7.7]
		];
		for (const [speed, color, base, amp, seed] of layers) {
			const off = dist * speed;
			ctx.fillStyle = color;
			ctx.beginPath();
			ctx.moveTo(-10, H);
			for (let x = -10; x <= viewW + 10; x += 12) {
				let y = base + hill(x + off, seed, amp);
				if (speed === 0.5)
					y -=
						Math.max(0, Math.sin((x + off) * 0.09) * 14) +
						(Math.floor((x + off) / 23) % 3 === 0 ? 10 : 0);
				ctx.lineTo(x, y);
			}
			ctx.lineTo(viewW + 10, H);
			ctx.closePath();
			ctx.fill();
			if (th.snow && speed < 0.3) {
				ctx.fillStyle = 'rgba(255,255,255,0.35)';
				for (let x = -10; x <= viewW + 10; x += 24) {
					const y = base + hill(x + off, seed, amp);
					ctx.fillRect(x, y, 12, 3);
				}
			}
		}

		// Obstacles.
		if (!v.title) {
			const half = g.params.gap / 2;
			// Between two steps everything is a little further right (smooth on 120/144 Hz).
			const lag = ((g.distance - g.prevDistance) / FP) * (1 - alpha);
			for (const o of g.obstacles) {
				const x = o.x / FP - camX + lag;
				if (x > viewW + 20 || x + OBSTACLE_WIDTH / FP < -20) continue;
				const c = o.center / FP;
				drawObstacle(ctx, x, c - half, c + half, o.style, th, v.colorblind, pal.outline, now);
			}
			for (const p of g.pickups) {
				const x = p.x / FP - camX + lag;
				if (x > viewW + 20 || x < -20) continue;
				drawPickup(ctx, x, p.y / FP, p.power, now, pal);
			}
		}

		// Ground with grass or snow.
		ctx.fillStyle = th.ground;
		ctx.fillRect(-20, GROUND_Y, viewW + 40, H - GROUND_Y + 20);
		ctx.fillStyle = th.groundTop;
		ctx.fillRect(-20, GROUND_Y, viewW + 40, 9);
		ctx.fillStyle = th.leaves[0];
		const goff = dist % 26;
		for (let x = -26 - goff; x < viewW + 26; x += 26) {
			ctx.beginPath();
			ctx.moveTo(x, GROUND_Y + 1);
			ctx.lineTo(x + 5, GROUND_Y - 6);
			ctx.lineTo(x + 9, GROUND_Y + 1);
			ctx.fill();
		}

		// The fox.
		const y = v.title ? 300 + Math.sin(now * 0.003) * 18 : lerp(g.prevY, g.y, alpha) / FP;
		const tilt = v.title
			? Math.sin(now * 0.002) * 0.08
			: Math.max(-0.5, Math.min(1.1, g.vy / FP / 9));
		if (g.shield) {
			ctx.strokeStyle = pal.shield;
			ctx.lineWidth = 2.5;
			ctx.globalAlpha = 0.6 + 0.3 * Math.sin(now * 0.01);
			ctx.beginPath();
			ctx.arc(foxScreen, y, 30, 0, Math.PI * 2);
			ctx.stroke();
			ctx.globalAlpha = 1;
		}
		if (!(g.grace > 0 && Math.floor(now / 80) % 2 === 0)) {
			drawFlyingFox(ctx, foxScreen, y, tilt, now, skin(v.skin), this.#kick);
		}
		if (g.magnet > 0) {
			ctx.strokeStyle = pal.magnet;
			ctx.globalAlpha = 0.25;
			ctx.beginPath();
			ctx.arc(foxScreen, y, 60 + (now % 600) / 20, 0, Math.PI * 2);
			ctx.stroke();
			ctx.globalAlpha = 1;
		}

		this.particles.draw(ctx, camX);

		// Falling leaves or snow (foreground).
		if (!v.reduced) {
			ctx.fillStyle = th.snow ? 'rgba(255,255,255,0.8)' : (th.leaves[1] ?? th.leaves[0]);
			for (let i = 0; i < 14; i++) {
				const lx =
					((((i * 137 - dist * 0.9 - now * 0.02) % (viewW + 40)) + viewW + 40) % (viewW + 40)) - 20;
				const ly = ((i * 71 + now * 0.04 * (1 + (i % 3) * 0.3)) % (H + 40)) - 20;
				ctx.beginPath();
				ctx.ellipse(lx, ly, th.snow ? 2 : 3.5, th.snow ? 2 : 1.6, now * 0.003 + i, 0, Math.PI * 2);
				ctx.fill();
			}
		}

		if (this.#flash > 0.02 && !v.reduced) {
			ctx.fillStyle = `rgba(255,240,210,${this.#flash * 0.35})`;
			ctx.fillRect(-20, -20, viewW + 40, H + 40);
		}
		ctx.setTransform(1, 0, 0, 1, 0, 0);
	}
}

function drawObstacle(
	ctx: CanvasRenderingContext2D,
	x: number,
	gapTop: number,
	gapBottom: number,
	style: number,
	th: Theme,
	colorblind: boolean,
	outline: string,
	now: number
): void {
	const w = OBSTACLE_WIDTH / FP;
	const kind = style % 4;
	ctx.save();
	if (kind === 0) {
		// A trunk with branches and a leafy rim at the opening.
		const bark = ctx.createLinearGradient(x, 0, x + w, 0);
		bark.addColorStop(0, '#3b2a1c');
		bark.addColorStop(0.5, '#6b4a2e');
		bark.addColorStop(1, '#3a281a');
		ctx.fillStyle = bark;
		ctx.fillRect(x + 6, -10, w - 12, gapTop + 10);
		ctx.fillRect(x + 6, gapBottom, w - 12, GROUND_Y - gapBottom);
		ctx.strokeStyle = 'rgba(0,0,0,0.25)';
		ctx.lineWidth = 2;
		for (let y = 10; y < gapTop - 10; y += 34) {
			ctx.beginPath();
			ctx.moveTo(x + 14, y);
			ctx.lineTo(x + 20, y + 14);
			ctx.stroke();
		}
		for (let y = gapBottom + 20; y < GROUND_Y; y += 34) {
			ctx.beginPath();
			ctx.moveTo(x + w - 16, y);
			ctx.lineTo(x + w - 22, y + 14);
			ctx.stroke();
		}
		ctx.fillStyle = th.leaves[0];
		for (const [cy, dir] of [
			[gapTop, -1],
			[gapBottom, 1]
		] as const) {
			ctx.beginPath();
			ctx.ellipse(x + w / 2, cy + dir * 4, w * 0.62, 12, 0, 0, Math.PI * 2);
			ctx.fill();
			ctx.strokeStyle = '#4a321e';
			ctx.lineWidth = 4;
			ctx.beginPath();
			ctx.moveTo(x + w / 2, cy + dir * 18);
			ctx.lineTo(x + w + 10, cy + dir * 32);
			ctx.stroke();
		}
	} else if (kind === 1) {
		// Rock teeth: a stalactite above, a stalagmite below.
		const rock = ctx.createLinearGradient(x, 0, x + w, 0);
		rock.addColorStop(0, '#4a4f5a');
		rock.addColorStop(0.5, '#7a808c');
		rock.addColorStop(1, '#3a3e48');
		ctx.fillStyle = rock;
		ctx.beginPath();
		ctx.moveTo(x - 4, -10);
		ctx.lineTo(x + w + 4, -10);
		ctx.lineTo(x + w, gapTop - 18);
		ctx.lineTo(x + w * 0.62, gapTop);
		ctx.lineTo(x + w * 0.38, gapTop - 6);
		ctx.lineTo(x, gapTop - 24);
		ctx.closePath();
		ctx.fill();
		ctx.beginPath();
		ctx.moveTo(x - 4, GROUND_Y);
		ctx.lineTo(x + w + 4, GROUND_Y);
		ctx.lineTo(x + w, gapBottom + 20);
		ctx.lineTo(x + w * 0.55, gapBottom);
		ctx.lineTo(x + w * 0.3, gapBottom + 8);
		ctx.lineTo(x, gapBottom + 26);
		ctx.closePath();
		ctx.fill();
		if (th.snow) {
			ctx.fillStyle = 'rgba(255,255,255,0.7)';
			ctx.fillRect(x - 4, -10, w + 8, 14);
		}
	} else if (kind === 2) {
		// A lantern gate: two posts, a beam at the opening, glowing lanterns.
		ctx.fillStyle = '#7a2a1c';
		ctx.fillRect(x + 8, -10, 12, gapTop + 10);
		ctx.fillRect(x + w - 20, -10, 12, gapTop + 10);
		ctx.fillRect(x + 8, gapBottom, 12, GROUND_Y - gapBottom);
		ctx.fillRect(x + w - 20, gapBottom, 12, GROUND_Y - gapBottom);
		ctx.fillStyle = '#3a1a12';
		ctx.fillRect(x - 6, gapTop - 14, w + 12, 14);
		ctx.fillRect(x - 6, gapBottom, w + 12, 14);
		const glow = 0.6 + 0.25 * Math.sin(now * 0.006 + x);
		for (const cy of [gapTop - 32, gapBottom + 30]) {
			ctx.fillStyle = `rgba(255,190,90,${glow * 0.35})`;
			ctx.beginPath();
			ctx.arc(x + w / 2, cy, 16, 0, Math.PI * 2);
			ctx.fill();
			ctx.fillStyle = '#f2b04a';
			ctx.beginPath();
			ctx.roundRect(x + w / 2 - 7, cy - 9, 14, 18, 5);
			ctx.fill();
		}
	} else {
		// A pile of logs (round ends) above and below.
		for (const [from, to] of [
			[-10, gapTop],
			[gapBottom, GROUND_Y]
		] as const) {
			ctx.fillStyle = '#5a3c22';
			ctx.fillRect(x + 4, from, w - 8, to - from);
			for (let y = from + 12; y < to - 6; y += 22) {
				ctx.fillStyle = '#c99a64';
				ctx.beginPath();
				ctx.ellipse(x + w / 2, y, 11, 9, 0, 0, Math.PI * 2);
				ctx.fill();
				ctx.strokeStyle = '#8a5f36';
				ctx.lineWidth = 1.5;
				ctx.beginPath();
				ctx.ellipse(x + w / 2, y, 6, 5, 0, 0, Math.PI * 2);
				ctx.stroke();
			}
		}
	}
	if (colorblind) {
		ctx.strokeStyle = outline;
		ctx.setLineDash([6, 4]);
		ctx.lineWidth = 2;
		ctx.strokeRect(x, -10, w, gapTop + 10);
		ctx.strokeRect(x, gapBottom, w, GROUND_Y - gapBottom);
	}
	ctx.restore();
}

function drawPickup(
	ctx: CanvasRenderingContext2D,
	x: number,
	y: number,
	power: string | null,
	now: number,
	pal: ReturnType<typeof palette>
): void {
	const bob = Math.sin(now * 0.006 + x * 0.05) * 3;
	ctx.save();
	ctx.translate(x, y + bob);
	if (power === null) {
		// A golden feather.
		ctx.rotate(Math.sin(now * 0.004 + x) * 0.4 - 0.6);
		ctx.fillStyle = GOLD;
		ctx.beginPath();
		ctx.moveTo(0, -12);
		ctx.quadraticCurveTo(8, -2, 0, 12);
		ctx.quadraticCurveTo(-8, -2, 0, -12);
		ctx.fill();
		ctx.strokeStyle = '#fff4c2';
		ctx.lineWidth = 1;
		ctx.beginPath();
		ctx.moveTo(0, -10);
		ctx.lineTo(0, 14);
		ctx.stroke();
	} else {
		const color = power === 'Shield' ? pal.shield : power === 'Slow' ? pal.slow : pal.magnet;
		ctx.fillStyle = 'rgba(0,0,0,0.35)';
		ctx.beginPath();
		ctx.arc(0, 0, 15, 0, Math.PI * 2);
		ctx.fill();
		ctx.strokeStyle = color;
		ctx.lineWidth = 2.5;
		ctx.beginPath();
		ctx.arc(0, 0, 13, 0, Math.PI * 2);
		ctx.stroke();
		ctx.fillStyle = color;
		ctx.strokeStyle = color;
		if (power === 'Shield') {
			ctx.beginPath();
			ctx.moveTo(0, -8);
			ctx.lineTo(7, -5);
			ctx.lineTo(6, 3);
			ctx.lineTo(0, 9);
			ctx.lineTo(-6, 3);
			ctx.lineTo(-7, -5);
			ctx.closePath();
			ctx.fill();
		} else if (power === 'Slow') {
			ctx.beginPath();
			ctx.moveTo(-6, -8);
			ctx.lineTo(6, -8);
			ctx.lineTo(-6, 8);
			ctx.lineTo(6, 8);
			ctx.closePath();
			ctx.fill();
		} else {
			ctx.lineWidth = 4;
			ctx.beginPath();
			ctx.arc(0, -1, 6, Math.PI, 0, false);
			ctx.lineTo(6, 7);
			ctx.moveTo(-6, -1);
			ctx.lineTo(-6, 7);
			ctx.stroke();
		}
	}
	ctx.restore();
}
