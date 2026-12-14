/**
 * Faza 38 — Długi Lis, the rules. A line-by-line port of
 * `lisek-games/src/snake.rs` (the server replays the turns). Change both
 * together; the shared fixtures catch drift.
 */
import { Rng, remEuclid } from '../engine/rng';

export interface SnakeParams {
	step_ticks: number;
	min_step_ticks: number;
	walls_kill: boolean;
	rocks_per_100: number;
	speedup_every: number;
}

export type Treat =
	'chicken' | 'berries' | 'egg' | 'fish' | 'golden' | 'slow' | 'shield' | 'shorten';
export type Cell = [number, number];
export interface Item {
	cell: Cell;
	treat: Treat;
	until: number;
}

export const TIMED_TICKS = 60 * 180;
export const QUEUE = 3;
export const DIRS: Cell[] = [
	[0, -1],
	[1, 0],
	[0, 1],
	[-1, 0]
];
export const BOARDS: Cell[] = [
	[24, 16],
	[16, 24],
	[20, 20],
	[30, 18],
	[18, 30]
];

const points = (t: Treat) => (t === 'egg' ? 2 : t === 'fish' ? 3 : 1);
const same = (a: Cell, b: Cell) => a[0] === b[0] && a[1] === b[1];

export class Snake {
	params: SnakeParams;
	readonly cols: number;
	readonly rows: number;
	readonly timed: boolean;
	#rng: Rng;
	tick = 0;
	/** Head first. */
	body: Cell[];
	/** Body before the last move (the renderer slides between the two). */
	prevBody: Cell[];
	dir = 1;
	queue: number[] = [];
	rocks: Cell[] = [];
	food: Item = { cell: [0, 0], treat: 'chicken', until: 0 };
	power: Item | null = null;
	grow = 0;
	stepTicks: number;
	countdown: number;
	score = 0;
	eaten = 0;
	maxLength = 3;
	golden = 0;
	slow = 0;
	shield = false;
	alive = true;
	streak = 0;
	lastEat = 0;
	goldensEaten = 0;
	moved = false;
	ate: Treat | null = null;
	shieldBroke = false;

	constructor(params: SnakeParams, cols: number, rows: number, timed: boolean, seed: number) {
		this.params = { ...params };
		this.cols = cols;
		this.rows = rows;
		this.timed = timed;
		this.#rng = new Rng(seed);
		const cx = Math.trunc(cols / 2);
		const cy = Math.trunc(rows / 2);
		this.body = [
			[cx, cy],
			[cx - 1, cy],
			[cx - 2, cy]
		];
		this.prevBody = this.body.map((c) => [c[0], c[1]] as Cell);
		const wanted = Math.trunc((cols * rows * params.rocks_per_100) / 100);
		let tries = 0;
		while (this.rocks.length < wanted && tries < 1000) {
			tries++;
			const c: Cell = [this.#rng.below(cols), this.#rng.below(rows)];
			if (Math.abs(c[1] - cy) <= 1 || this.rocks.some((r) => same(r, c))) continue;
			this.rocks.push(c);
		}
		this.stepTicks = params.step_ticks;
		this.countdown = params.step_ticks;
		this.food = this.#place(null);
	}

	#occupied(c: Cell): boolean {
		return (
			this.body.some((b) => same(b, c)) ||
			this.rocks.some((r) => same(r, c)) ||
			same(this.food.cell, c) ||
			(this.power !== null && same(this.power.cell, c))
		);
	}

	#freeCell(): Cell {
		const total = this.cols * this.rows;
		let free = 0;
		for (let i = 0; i < total; i++)
			if (!this.#occupied([i % this.cols, Math.trunc(i / this.cols)])) free++;
		if (free === 0) return this.body[0];
		let k = this.#rng.below(free);
		for (let i = 0; i < total; i++) {
			const c: Cell = [i % this.cols, Math.trunc(i / this.cols)];
			if (!this.#occupied(c)) {
				if (k === 0) return c;
				k--;
			}
		}
		return this.body[0];
	}

	#place(power: Treat | null): Item {
		const cell = this.#freeCell();
		if (power !== null) return { cell, treat: power, until: this.tick + 420 };
		const r = this.#rng.below(10);
		const treat: Treat = r <= 3 ? 'chicken' : r <= 6 ? 'berries' : r <= 8 ? 'egg' : 'fish';
		return { cell, treat, until: 0 };
	}

	turn(dir: number): void {
		if (dir < 0 || dir > 3 || this.queue.length >= QUEUE) return;
		const last = this.queue.length ? this.queue[this.queue.length - 1] : this.dir;
		if (dir === last || (dir + 2) % 4 === last) return;
		this.queue.push(dir);
	}

	step(): boolean {
		if (!this.alive) return false;
		this.tick += 1;
		this.moved = false;
		this.ate = null;
		this.shieldBroke = false;
		if (this.timed && this.tick >= TIMED_TICKS) {
			this.alive = false;
			return false;
		}
		if (this.power && this.tick >= this.power.until) this.power = null;
		this.golden = Math.max(this.golden - 1, 0);
		this.slow = Math.max(this.slow - 1, 0);
		this.countdown -= 1;
		if (this.countdown > 0) return true;
		this.countdown = this.stepTicks + (this.slow > 0 ? 4 : 0);
		if (this.queue.length) this.dir = this.queue.shift()!;
		const [dx, dy] = DIRS[this.dir];
		const head = this.body[0];
		let next: Cell = [head[0] + dx, head[1] + dy];
		const outside = next[0] < 0 || next[1] < 0 || next[0] >= this.cols || next[1] >= this.rows;
		if (outside && !this.params.walls_kill)
			next = [remEuclid(next[0], this.cols), remEuclid(next[1], this.rows)];
		const tailMoves = this.grow === 0;
		const upto = this.body.length - (tailMoves ? 1 : 0);
		let hitsBody = false;
		for (let i = 0; i < upto; i++) if (same(this.body[i], next)) hitsBody = true;
		if ((outside && this.params.walls_kill) || hitsBody || this.rocks.some((r) => same(r, next))) {
			if (this.shield) {
				this.shield = false;
				this.shieldBroke = true;
				this.queue.length = 0;
				return true;
			}
			this.alive = false;
			return false;
		}
		this.prevBody = this.body.slice();
		this.body.unshift(next);
		if (this.grow > 0) this.grow -= 1;
		else this.body.pop();
		this.moved = true;
		if (same(next, this.food.cell)) {
			const treat = this.food.treat;
			this.streak = this.tick - this.lastEat < 360 ? this.streak + 1 : 0;
			this.lastEat = this.tick;
			this.score += points(treat) * (this.golden > 0 ? 2 : 1);
			this.eaten += 1;
			this.grow += 1;
			this.ate = treat;
			if (this.params.speedup_every > 0 && this.eaten % this.params.speedup_every === 0) {
				this.stepTicks = Math.max(this.stepTicks - 1, this.params.min_step_ticks);
			}
			this.food = this.#place(null);
			if (this.power === null && this.eaten % 5 === 0) {
				const k = this.#rng.below(4);
				const kind: Treat = k === 0 ? 'golden' : k === 1 ? 'slow' : k === 2 ? 'shield' : 'shorten';
				this.power = this.#place(kind);
			}
		} else if (this.power && same(this.power.cell, next)) {
			const p = this.power;
			this.power = null;
			this.ate = p.treat;
			if (p.treat === 'golden') {
				this.golden = 600;
				this.goldensEaten += 1;
			} else if (p.treat === 'slow') this.slow = 480;
			else if (p.treat === 'shield') this.shield = true;
			else if (p.treat === 'shorten') {
				const keep = Math.max(this.body.length - 3, 3);
				this.body.length = Math.min(this.body.length, keep);
				this.grow = 0;
			}
		}
		this.maxLength = Math.max(this.maxLength, this.body.length + this.grow);
		return true;
	}
}

export interface SnakeReplay {
	score: number;
	ticks: number;
	over: boolean;
}

export function replaySnake(
	params: SnakeParams,
	cols: number,
	rows: number,
	timed: boolean,
	seed: number,
	turns: [number, number][],
	ticks: number
): SnakeReplay {
	const s = new Snake(params, cols, rows, timed, seed);
	let i = 0;
	for (let t = 0; t < ticks; t++) {
		while (i < turns.length && turns[i][0] === t) s.turn(turns[i++][1]);
		if (!s.step()) break;
	}
	return { score: s.score, ticks: s.tick, over: !s.alive };
}
