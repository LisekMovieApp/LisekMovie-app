/**
 * Faza 38 — Długi Lis, the picture: a long fox (a fox head, a body with
 * patches and a bushy tail) gliding cell to cell, treats and power-ups,
 * rocks, walls that show whether they kill, particles and shake.
 */
import { drawFoxHead } from '../engine/fox';
import { GOLD, palette, skin, theme } from '../engine/look';
import { Particles, Shake } from '../engine/particles';
import type { Cell, Snake, Treat } from './sim';

export interface SnakeView {
	skin: string;
	theme: string;
	colorblind: boolean;
	reduced: boolean;
	/** Faza 39: low graphics quality. */
	low?: boolean;
}

const TREAT_COLORS: Record<Treat, string> = {
	chicken: '#e0a060',
	berries: '#7a4fd0',
	egg: '#f4efe2',
	fish: '#6ab0d8',
	golden: '#f2c64a',
	slow: '#b07cff',
	shield: '#4fb3ff',
	shorten: '#ff8a5a'
};

export class SnakeRenderer {
	particles = new Particles(140);
	shake = new Shake();
	#happy = 0;
	#angle = 0;

	effects(s: Snake, cell: number, ox: number, oy: number): void {
		if (s.ate) {
			this.#happy = 18;
			const [x, y] = s.body[0];
			this.particles.emit(
				ox + (x + 0.5) * cell,
				oy + (y + 0.5) * cell,
				s.ate === 'golden' ? 22 : 12,
				{
					color: TREAT_COLORS[s.ate],
					speed: cell * 0.08,
					size: cell * 0.09,
					life: 26,
					shape: 2
				}
			);
		}
		if (s.shieldBroke) this.shake.kick(cell * 0.4);
		if (!s.alive) {
			this.shake.kick(cell * 0.6);
			const [x, y] = s.body[0];
			this.particles.emit(ox + (x + 0.5) * cell, oy + (y + 0.5) * cell, 24, {
				color: '#e2763a',
				speed: cell * 0.12,
				size: cell * 0.1,
				life: 40,
				gravity: 0.05
			});
		}
	}

	step(): void {
		this.particles.step();
		this.shake.step();
		if (this.#happy > 0) this.#happy--;
	}

	/** Cell size and the board's top-left corner for a canvas. */
	layout(w: number, h: number, s: Snake): { cell: number; ox: number; oy: number } {
		const cell = Math.floor(Math.min((w - 16) / s.cols, (h - 16) / s.rows));
		return {
			cell,
			ox: Math.floor((w - cell * s.cols) / 2),
			oy: Math.floor((h - cell * s.rows) / 2)
		};
	}

	draw(
		ctx: CanvasRenderingContext2D,
		w: number,
		h: number,
		s: Snake,
		alpha: number,
		now: number,
		v: SnakeView,
		title: boolean
	): void {
		const th = theme(v.theme);
		const pal = palette(v.colorblind);
		const sk = skin(v.skin);
		this.shake.enabled = !v.reduced;
		this.particles.enabled = !v.low;
		const { cell, ox, oy } = this.layout(w, h, s);
		const [sx, sy] = this.shake.offset();
		ctx.setTransform(1, 0, 0, 1, sx, sy);
		const bg = ctx.createLinearGradient(0, 0, 0, h);
		bg.addColorStop(0, th.sky[0]);
		bg.addColorStop(1, th.mid);
		ctx.fillStyle = bg;
		ctx.fillRect(-20, -20, w + 40, h + 40);

		// The board: a soft checkerboard.
		ctx.fillStyle = th.near;
		ctx.fillRect(ox, oy, cell * s.cols, cell * s.rows);
		ctx.fillStyle = 'rgba(255,255,255,0.035)';
		for (let y = 0; y < s.rows; y++)
			for (let x = y % 2; x < s.cols; x += 2)
				ctx.fillRect(ox + x * cell, oy + y * cell, cell, cell);
		// Walls: solid when they kill, dashed when the fox goes through.
		ctx.strokeStyle = s.params.walls_kill ? GOLD : 'rgba(189,162,77,0.45)';
		ctx.lineWidth = Math.max(2, cell * 0.12);
		ctx.setLineDash(s.params.walls_kill ? [] : [cell * 0.4, cell * 0.3]);
		ctx.strokeRect(
			ox - ctx.lineWidth / 2,
			oy - ctx.lineWidth / 2,
			cell * s.cols + ctx.lineWidth,
			cell * s.rows + ctx.lineWidth
		);
		ctx.setLineDash([]);

		for (const [x, y] of s.rocks) drawRock(ctx, ox + x * cell, oy + y * cell, cell, th.snow);
		drawTreat(ctx, ox, oy, cell, s.food.cell, s.food.treat, now, v.colorblind);
		if (s.power) {
			const left = s.power.until - s.tick;
			if (left > 90 || Math.floor(now / 120) % 2 === 0)
				drawTreat(ctx, ox, oy, cell, s.power.cell, s.power.treat, now, v.colorblind);
		}

		// The body, gliding from the previous cells to the current ones.
		const progress = title
			? 1
			: Math.min(1, Math.max(0, (s.stepTicks - s.countdown + alpha) / Math.max(1, s.stepTicks)));
		const pts: [number, number][] = [];
		for (let i = 0; i < s.body.length; i++) {
			const to = s.body[i];
			const from: Cell = s.prevBody[i] ?? s.prevBody[s.prevBody.length - 1] ?? to;
			const jump = Math.abs(to[0] - from[0]) + Math.abs(to[1] - from[1]) > 1;
			const t = jump ? 1 : progress;
			pts.push([
				ox + (from[0] + (to[0] - from[0]) * t + 0.5) * cell,
				oy + (from[1] + (to[1] - from[1]) * t + 0.5) * cell
			]);
		}
		ctx.lineCap = 'round';
		ctx.lineJoin = 'round';
		// Draw segment by segment (a wrap-around jump breaks the line).
		const body = (width: number, color: string) => {
			ctx.strokeStyle = color;
			ctx.lineWidth = width;
			ctx.beginPath();
			for (let i = 0; i < pts.length; i++) {
				const [x, y] = pts[i];
				if (
					i === 0 ||
					Math.abs(x - pts[i - 1][0]) > cell * 1.5 ||
					Math.abs(y - pts[i - 1][1]) > cell * 1.5
				)
					ctx.moveTo(x, y);
				else ctx.lineTo(x, y);
			}
			ctx.stroke();
		};
		body(cell * 0.78, sk.furDark);
		body(cell * 0.66, sk.fur);
		// Patches along the back.
		ctx.fillStyle = sk.belly;
		for (let i = 2; i < pts.length - 1; i += 3) {
			ctx.beginPath();
			ctx.arc(pts[i][0], pts[i][1], cell * 0.15, 0, Math.PI * 2);
			ctx.fill();
		}
		// The bushy tail at the end.
		const tail = pts[pts.length - 1];
		const before = pts[pts.length - 2] ?? tail;
		const ta = Math.atan2(tail[1] - before[1], tail[0] - before[0]);
		ctx.save();
		ctx.translate(tail[0], tail[1]);
		ctx.rotate(ta + Math.sin(now * 0.01) * 0.25);
		ctx.fillStyle = sk.fur;
		ctx.beginPath();
		ctx.ellipse(cell * 0.35, 0, cell * 0.6, cell * 0.36, 0, 0, Math.PI * 2);
		ctx.fill();
		ctx.fillStyle = sk.tip;
		ctx.beginPath();
		ctx.ellipse(cell * 0.78, 0, cell * 0.24, cell * 0.22, 0, 0, Math.PI * 2);
		ctx.fill();
		ctx.restore();

		// The head turns smoothly towards where it goes.
		const [dx, dy] = [
			[0, -1],
			[1, 0],
			[0, 1],
			[-1, 0]
		][s.dir];
		const target = Math.atan2(dy, dx);
		let diff = target - this.#angle;
		while (diff > Math.PI) diff -= Math.PI * 2;
		while (diff < -Math.PI) diff += Math.PI * 2;
		this.#angle += diff * (v.reduced ? 1 : 0.35);
		const [hx, hy] = pts[0];
		const f = s.food.cell;
		const near = Math.abs(f[0] - s.body[0][0]) + Math.abs(f[1] - s.body[0][1]) <= 2;
		if (s.golden > 0) {
			ctx.fillStyle = 'rgba(242,198,74,0.25)';
			ctx.beginPath();
			ctx.arc(hx, hy, cell * 0.9, 0, Math.PI * 2);
			ctx.fill();
		}
		if (s.shield) {
			ctx.strokeStyle = pal.shield;
			ctx.lineWidth = 2;
			ctx.beginPath();
			ctx.arc(hx, hy, cell * 0.8, 0, Math.PI * 2);
			ctx.stroke();
		}
		drawFoxHead(
			ctx,
			hx,
			hy,
			this.#angle,
			cell * 1.05,
			sk,
			!s.alive ? 2 : this.#happy > 0 ? 1 : 0,
			near && s.alive ? 0.8 : 0
		);

		this.particles.draw(ctx);
		ctx.setTransform(1, 0, 0, 1, 0, 0);
	}
}

function drawRock(ctx: CanvasRenderingContext2D, x: number, y: number, c: number, snow: boolean) {
	ctx.fillStyle = '#5a5f6a';
	ctx.beginPath();
	ctx.moveTo(x + c * 0.1, y + c * 0.9);
	ctx.lineTo(x + c * 0.25, y + c * 0.25);
	ctx.lineTo(x + c * 0.6, y + c * 0.1);
	ctx.lineTo(x + c * 0.9, y + c * 0.45);
	ctx.lineTo(x + c * 0.85, y + c * 0.9);
	ctx.closePath();
	ctx.fill();
	ctx.fillStyle = snow ? 'rgba(255,255,255,0.8)' : 'rgba(255,255,255,0.12)';
	ctx.beginPath();
	ctx.moveTo(x + c * 0.25, y + c * 0.3);
	ctx.lineTo(x + c * 0.6, y + c * 0.15);
	ctx.lineTo(x + c * 0.7, y + c * 0.3);
	ctx.closePath();
	ctx.fill();
}

function drawTreat(
	ctx: CanvasRenderingContext2D,
	ox: number,
	oy: number,
	c: number,
	cell: Cell,
	treat: Treat,
	now: number,
	colorblind: boolean
) {
	const x = ox + (cell[0] + 0.5) * c;
	const y = oy + (cell[1] + 0.5) * c + Math.sin(now * 0.005 + cell[0]) * c * 0.06;
	const r = c * 0.36;
	ctx.save();
	ctx.translate(x, y);
	ctx.fillStyle = TREAT_COLORS[treat];
	switch (treat) {
		case 'chicken':
			ctx.beginPath();
			ctx.ellipse(-r * 0.2, -r * 0.1, r * 0.75, r * 0.6, -0.6, 0, Math.PI * 2);
			ctx.fill();
			ctx.fillStyle = '#f6efe2';
			ctx.fillRect(r * 0.3, r * 0.2, r * 0.55, r * 0.22);
			break;
		case 'berries':
			for (const [bx, by] of [
				[-0.35, 0.2],
				[0.35, 0.2],
				[0, -0.35]
			]) {
				ctx.beginPath();
				ctx.arc(bx * r, by * r, r * 0.42, 0, Math.PI * 2);
				ctx.fill();
			}
			ctx.fillStyle = '#5a8a3a';
			ctx.fillRect(-r * 0.1, -r * 0.95, r * 0.2, r * 0.4);
			break;
		case 'egg':
			ctx.beginPath();
			ctx.ellipse(0, 0, r * 0.62, r * 0.82, 0, 0, Math.PI * 2);
			ctx.fill();
			break;
		case 'fish':
			ctx.beginPath();
			ctx.ellipse(-r * 0.15, 0, r * 0.7, r * 0.42, 0, 0, Math.PI * 2);
			ctx.fill();
			ctx.beginPath();
			ctx.moveTo(r * 0.45, 0);
			ctx.lineTo(r * 0.95, -r * 0.45);
			ctx.lineTo(r * 0.95, r * 0.45);
			ctx.closePath();
			ctx.fill();
			break;
		default: {
			// Power-ups: a glowing badge with a symbol.
			ctx.globalAlpha = 0.35 + 0.15 * Math.sin(now * 0.01);
			ctx.beginPath();
			ctx.arc(0, 0, r * 1.25, 0, Math.PI * 2);
			ctx.fill();
			ctx.globalAlpha = 1;
			ctx.beginPath();
			ctx.arc(0, 0, r * 0.85, 0, Math.PI * 2);
			ctx.fill();
			ctx.fillStyle = '#111';
			ctx.strokeStyle = '#111';
			ctx.lineWidth = Math.max(1.5, r * 0.18);
			if (treat === 'golden') {
				ctx.beginPath();
				for (let i = 0; i < 10; i++) {
					const a = (i / 10) * Math.PI * 2 - Math.PI / 2;
					const rr = i % 2 ? r * 0.25 : r * 0.55;
					ctx.lineTo(Math.cos(a) * rr, Math.sin(a) * rr);
				}
				ctx.closePath();
				ctx.fill();
			} else if (treat === 'slow') {
				ctx.beginPath();
				ctx.moveTo(-r * 0.35, -r * 0.45);
				ctx.lineTo(r * 0.35, -r * 0.45);
				ctx.lineTo(-r * 0.35, r * 0.45);
				ctx.lineTo(r * 0.35, r * 0.45);
				ctx.closePath();
				ctx.fill();
			} else if (treat === 'shield') {
				ctx.beginPath();
				ctx.moveTo(0, -r * 0.5);
				ctx.lineTo(r * 0.42, -r * 0.3);
				ctx.lineTo(r * 0.35, r * 0.15);
				ctx.lineTo(0, r * 0.52);
				ctx.lineTo(-r * 0.35, r * 0.15);
				ctx.lineTo(-r * 0.42, -r * 0.3);
				ctx.closePath();
				ctx.fill();
			} else {
				ctx.beginPath();
				ctx.moveTo(-r * 0.4, -r * 0.4);
				ctx.lineTo(r * 0.4, r * 0.4);
				ctx.moveTo(r * 0.4, -r * 0.4);
				ctx.lineTo(-r * 0.4, r * 0.4);
				ctx.stroke();
			}
		}
	}
	if (colorblind && ['golden', 'slow', 'shield', 'shorten'].includes(treat)) {
		ctx.strokeStyle = '#fff';
		ctx.lineWidth = 1.5;
		ctx.setLineDash([3, 2]);
		ctx.beginPath();
		ctx.arc(0, 0, r * 1.05, 0, Math.PI * 2);
		ctx.stroke();
		ctx.setLineDash([]);
	}
	ctx.restore();
}
