/**
 * Faza 38 — Flappy Fox, the rules. A line-by-line port of
 * `lisek-games/src/flappy.rs`: integers only, 60 steps a second, the
 * server replays the flaps and must arrive at the same score. Change both
 * together (the shared fixtures in `lisek-games/fixtures` catch drift).
 */
import { Rng, div, triangle } from '../engine/rng';

export const FP = 256;
export const WORLD_HEIGHT = 600 * FP;
export const GROUND = 560 * FP;
export const FOX_X = 180 * FP;
export const FOX_HALF_W = 17 * FP;
export const FOX_HALF_H = 13 * FP;
export const OBSTACLE_WIDTH = 72 * FP;
export const SPAWN_AHEAD = 1500 * FP;
export const FIRST_OBSTACLE = 620 * FP;
export const COIN_RADIUS = 14 * FP;

export interface FlappyParams {
	gravity: number;
	flap: number;
	max_fall: number;
	speed: number;
	speed_step: number;
	speed_max: number;
	gap: number;
	spacing: number;
	max_shift: number;
	move_amp_min: number;
	move_amp_max: number;
	move_period_min: number;
	move_period_max: number;
	wind_percent: number;
	wind_period: number;
}

export type PowerKind = 'Shield' | 'Slow' | 'Magnet';

export interface Obstacle {
	x: number;
	base: number;
	amp: number;
	period: number;
	phase: number;
	center: number;
	passed: boolean;
	style: number;
}

export interface Pickup {
	x: number;
	y: number;
	power: PowerKind | null;
	taken: boolean;
}

export class Flappy {
	readonly params: FlappyParams;
	readonly extended: boolean;
	#rng: Rng;
	tick = 0;
	y = 300 * FP;
	vy = 0;
	prevY = 300 * FP;
	speed: number;
	obstacles: Obstacle[] = [];
	pickups: Pickup[] = [];
	score = 0;
	passed = 0;
	coins = 0;
	combo = 0;
	bestCombo = 0;
	powerups = 0;
	shield = false;
	grace = 0;
	slow = 0;
	magnet = 0;
	alive = true;
	distance = 0;
	prevDistance = 0;
	#made = 0;
	/** Events of the last step, for sounds and effects. */
	events = {
		passed: 0,
		coin: 0,
		power: null as PowerKind | null,
		shieldBroke: false,
		nearMiss: false
	};

	constructor(params: FlappyParams, extended: boolean, seed: number) {
		this.params = params;
		this.extended = extended;
		this.#rng = new Rng(seed);
		this.speed = params.speed;
		this.#spawn(FIRST_OBSTACLE);
		while (
			this.obstacles.length &&
			this.obstacles[this.obstacles.length - 1].x < FOX_X + SPAWN_AHEAD
		) {
			this.#spawn(this.obstacles[this.obstacles.length - 1].x + params.spacing * FP);
		}
	}

	#spawn(x: number) {
		const p = this.params;
		const rng = this.#rng;
		const half = div(p.gap * FP, 2);
		const amp = p.move_amp_max > 0 ? rng.range(p.move_amp_min, p.move_amp_max) * FP : 0;
		const lo = 70 * FP + half + amp;
		const hi = GROUND - 50 * FP - half - amp;
		const last = this.obstacles[this.obstacles.length - 1];
		const previous = last ? last.base : 300 * FP;
		const shift = p.max_shift * FP;
		const lo2 = Math.max(lo, previous - shift);
		const hi2 = Math.max(Math.min(hi, previous + shift), lo2);
		const base = rng.range(div(lo2, FP), div(hi2, FP)) * FP;
		const period = amp > 0 ? rng.range(p.move_period_min, p.move_period_max) : 0;
		const phase = period > 0 ? rng.range(0, period - 1) : 0;
		const style = rng.below(8);
		this.obstacles.push({ x, base, amp, period, phase, center: base, passed: false, style });
		this.#made += 1;
		if (this.extended && this.#made > 1) {
			const mid = x - div(p.spacing * FP, 2) + div(OBSTACLE_WIDTH, 2);
			const y = div(previous + base, 2) + rng.range(-40, 40) * FP;
			let power: PowerKind | null = null;
			if (this.#made % 7 === 0) {
				const k = rng.below(3);
				power = k === 0 ? 'Shield' : k === 1 ? 'Slow' : 'Magnet';
			}
			if (power !== null || rng.chance(55)) {
				this.pickups.push({
					x: mid,
					y: Math.min(Math.max(y, 60 * FP), GROUND - 60 * FP),
					power,
					taken: false
				});
			}
		}
	}

	step(flap: boolean): boolean {
		const ev = this.events;
		ev.passed = 0;
		ev.coin = 0;
		ev.power = null;
		ev.shieldBroke = false;
		ev.nearMiss = false;
		if (!this.alive) return false;
		const p = this.params;
		this.tick += 1;
		this.prevY = this.y;
		this.prevDistance = this.distance;
		if (flap) this.vy = p.flap;
		let gravity = p.gravity;
		if (p.wind_percent > 0 && p.wind_period > 0) {
			gravity += div(p.gravity * triangle(this.tick, p.wind_period, p.wind_percent), 100);
		}
		this.vy = Math.min(this.vy + gravity, p.max_fall);
		this.y += this.vy;
		if (this.y < FOX_HALF_H) {
			this.y = FOX_HALF_H;
			this.vy = Math.max(this.vy, 0);
		}
		const speed = this.slow > 0 ? div(this.speed * 6, 10) : this.speed;
		this.distance += speed;
		this.slow = Math.max(this.slow - 1, 0);
		this.magnet = Math.max(this.magnet - 1, 0);
		this.grace = Math.max(this.grace - 1, 0);

		for (const o of this.obstacles) {
			o.x -= speed;
			o.center = o.base + triangle(this.tick + o.phase, o.period, o.amp);
		}
		for (const c of this.pickups) {
			c.x -= speed;
			if (this.magnet > 0 && !c.taken && c.power === null && Math.abs(c.x - FOX_X) < 160 * FP) {
				c.y += div(this.y - c.y, 6);
				c.x += div(FOX_X - c.x, 6);
			}
		}

		const halfGap = div(p.gap * FP, 2);
		for (const o of this.obstacles) {
			if (!o.passed && o.x + OBSTACLE_WIDTH < FOX_X - FOX_HALF_W) {
				const near =
					Math.min(Math.abs(this.y - (o.center - halfGap)), Math.abs(o.center + halfGap - this.y)) <
					34 * FP;
				o.passed = true;
				this.passed += 1;
				this.score += 1;
				ev.passed += 1;
				if (this.extended) {
					if (near) {
						this.combo += 1;
						this.bestCombo = Math.max(this.bestCombo, this.combo);
						this.score += Math.min(this.combo, 5);
						ev.nearMiss = true;
					} else {
						this.combo = 0;
					}
				}
				this.speed = Math.min(this.speed + p.speed_step, p.speed_max);
			}
		}

		for (const c of this.pickups) {
			if (
				!c.taken &&
				Math.abs(c.x - FOX_X) < FOX_HALF_W + COIN_RADIUS &&
				Math.abs(c.y - this.y) < FOX_HALF_H + COIN_RADIUS
			) {
				c.taken = true;
				if (c.power === null) {
					this.coins += 1;
					this.score += 1;
					ev.coin += 1;
				} else {
					ev.power = c.power;
					this.powerups += 1;
					if (c.power === 'Shield') this.shield = true;
					else if (c.power === 'Slow') this.slow = 300;
					else this.magnet = 420;
				}
			}
		}

		let hit = this.y + FOX_HALF_H >= GROUND;
		for (const o of this.obstacles) {
			if (o.x < FOX_X + FOX_HALF_W && o.x + OBSTACLE_WIDTH > FOX_X - FOX_HALF_W) {
				const top = o.center - halfGap;
				const bottom = o.center + halfGap;
				if (this.y - FOX_HALF_H < top || this.y + FOX_HALF_H > bottom) hit = true;
			}
		}
		if (hit && this.grace === 0) {
			if (this.shield && this.y + FOX_HALF_H < GROUND) {
				this.shield = false;
				this.grace = 75;
				ev.shieldBroke = true;
			} else {
				this.alive = false;
			}
		}
		if (this.y + FOX_HALF_H >= GROUND) {
			this.y = GROUND - FOX_HALF_H;
			this.alive = false;
		}

		if (this.obstacles.some((o) => o.x + OBSTACLE_WIDTH <= -200 * FP)) {
			this.obstacles = this.obstacles.filter((o) => o.x + OBSTACLE_WIDTH > -200 * FP);
		}
		if (this.pickups.some((c) => c.x <= -200 * FP || c.taken)) {
			this.pickups = this.pickups.filter((c) => c.x > -200 * FP && !c.taken);
		}
		for (;;) {
			const last = this.obstacles[this.obstacles.length - 1];
			if (!last || last.x >= FOX_X + SPAWN_AHEAD) break;
			this.#spawn(last.x + p.spacing * FP);
		}
		return this.alive;
	}
}

export interface FlappyReplay {
	score: number;
	ticks: number;
	crashed: boolean;
}

/** Same as the server's `flappy::replay` (for tests and the fixtures). */
export function replayFlappy(
	params: FlappyParams,
	extended: boolean,
	seed: number,
	flaps: number[],
	ticks: number
): FlappyReplay {
	const g = new Flappy(params, extended, seed);
	let next = 0;
	for (let t = 0; t < ticks; t++) {
		const flap = flaps[next] === t;
		if (flap) next++;
		if (!g.step(flap)) break;
	}
	return { score: g.score, ticks: g.tick, crashed: !g.alive };
}
