/**
 * Faza 38 — a fixed pool of particles (puffs, sparks, leaves, debris):
 * no allocation while playing; the oldest particle is reused when full.
 */
export interface Particle {
	x: number;
	y: number;
	vx: number;
	vy: number;
	life: number;
	max: number;
	size: number;
	color: string;
	gravity: number;
	shape: 0 | 1 | 2;
}

export class Particles {
	readonly items: Particle[];
	#next = 0;
	enabled = true;

	constructor(size = 160) {
		this.items = Array.from({ length: size }, () => ({
			x: 0,
			y: 0,
			vx: 0,
			vy: 0,
			life: 0,
			max: 1,
			size: 1,
			color: '#fff',
			gravity: 0,
			shape: 0 as const
		}));
	}

	emit(
		x: number,
		y: number,
		count: number,
		o: {
			speed?: number;
			color: string;
			size?: number;
			life?: number;
			gravity?: number;
			spread?: number;
			angle?: number;
			shape?: 0 | 1 | 2;
		}
	): void {
		if (!this.enabled) return;
		for (let i = 0; i < count; i++) {
			const p = this.items[this.#next];
			this.#next = (this.#next + 1) % this.items.length;
			const a = (o.angle ?? 0) + (Math.random() - 0.5) * (o.spread ?? Math.PI * 2);
			const s = (o.speed ?? 2) * (0.4 + Math.random() * 0.8);
			p.x = x;
			p.y = y;
			p.vx = Math.cos(a) * s;
			p.vy = Math.sin(a) * s;
			p.max = p.life = (o.life ?? 40) * (0.6 + Math.random() * 0.6);
			p.size = (o.size ?? 3) * (0.6 + Math.random() * 0.8);
			p.color = o.color;
			p.gravity = o.gravity ?? 0;
			p.shape = o.shape ?? 0;
		}
	}

	/** One step (1/60 s). */
	step(): void {
		for (const p of this.items) {
			if (p.life <= 0) continue;
			p.life -= 1;
			p.vy += p.gravity;
			p.x += p.vx;
			p.y += p.vy;
			p.vx *= 0.98;
		}
	}

	draw(ctx: CanvasRenderingContext2D, offsetX = 0): void {
		for (const p of this.items) {
			if (p.life <= 0) continue;
			ctx.globalAlpha = Math.max(0, p.life / p.max);
			ctx.fillStyle = p.color;
			if (p.shape === 1) {
				ctx.fillRect(p.x - offsetX - p.size / 2, p.y - p.size / 2, p.size, p.size);
			} else if (p.shape === 2) {
				ctx.beginPath();
				ctx.ellipse(p.x - offsetX, p.y, p.size, p.size * 0.45, p.life * 0.15, 0, Math.PI * 2);
				ctx.fill();
			} else {
				ctx.beginPath();
				ctx.arc(p.x - offsetX, p.y, p.size, 0, Math.PI * 2);
				ctx.fill();
			}
		}
		ctx.globalAlpha = 1;
	}

	clear(): void {
		for (const p of this.items) p.life = 0;
	}
}

/** Screen shake that fades out (off with reduced motion). */
export class Shake {
	#power = 0;
	enabled = true;
	kick(power: number): void {
		if (this.enabled) this.#power = Math.max(this.#power, power);
	}
	step(): void {
		this.#power *= 0.88;
		if (this.#power < 0.2) this.#power = 0;
	}
	offset(): [number, number] {
		if (!this.#power) return [0, 0];
		return [(Math.random() - 0.5) * this.#power, (Math.random() - 0.5) * this.#power];
	}
}
