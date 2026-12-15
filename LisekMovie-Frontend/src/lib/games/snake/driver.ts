/**
 * Faza 38 — Długi Lis for the game stage: turns are buffered (no lost
 * corners), recorded with their step for the server's replay, and the
 * board size follows the screen.
 */
import type { GameDriver } from '../ui/GameStage.svelte';
import type { Action } from '../engine/input';
import type { RunResponse } from '../engine/api';
import { BOARDS, Snake, type SnakeParams } from './sim';
import { SnakeRenderer, type SnakeView } from './render';

const TITLE: SnakeParams = {
	step_ticks: 9,
	min_step_ticks: 9,
	walls_kill: false,
	rocks_per_100: 0,
	speedup_every: 0
};
const DIR: Partial<Record<Action, number>> = { up: 0, right: 1, down: 2, left: 3 };

/** The allowed board whose shape is closest to the screen's. */
export function boardFor(width: number, height: number): [number, number] {
	const ratio = width / Math.max(1, height);
	let best = BOARDS[0];
	for (const b of BOARDS)
		if (Math.abs(Math.log(b[0] / b[1] / ratio)) < Math.abs(Math.log(best[0] / best[1] / ratio)))
			best = b;
	return [best[0], best[1]];
}

export class SnakeDriver implements GameDriver {
	game = new Snake(TITLE, 20, 20, false, 7);
	renderer = new SnakeRenderer();
	turns: [number, number][] = [];
	#pending: number[] = [];
	#lastIdle = 0;
	#layout = { cell: 20, ox: 0, oy: 0 };
	sound?: GameDriver['sound'];
	view: () => SnakeView;

	constructor(view: () => SnakeView) {
		this.view = view;
	}

	start(run: RunResponse): void {
		const p = run.params;
		if (p.game !== 'dlugi-lis') throw new Error('not a dlugi-lis ticket');
		this.game = new Snake(p.params as SnakeParams, p.cols, p.rows, p.timed, run.seed);
		this.turns = [];
		this.#pending = [];
		this.renderer.particles.clear();
	}

	step(): boolean {
		for (const d of this.#pending) {
			this.turns.push([this.game.tick, d]);
			this.game.turn(d);
		}
		this.#pending.length = 0;
		const alive = this.game.step();
		const g = this.game;
		if (g.ate) {
			if (g.ate === 'golden') this.sound?.('golden');
			else if (['slow', 'shield', 'shorten'].includes(g.ate)) this.sound?.('power');
			else this.sound?.('eat', Math.min(g.streak, 12));
		}
		if (g.shieldBroke) this.sound?.('shield');
		if (!alive && !(g.timed && g.tick >= 60 * 180)) this.sound?.('hit');
		const { cell, ox, oy } = this.#layout;
		this.renderer.effects(g, cell, ox, oy);
		this.renderer.step();
		return alive;
	}

	action(a: Action): void {
		const d = DIR[a];
		if (d !== undefined && this.#pending.length < 4) this.#pending.push(d);
	}

	touch(dir: number | null): void {
		if (dir !== null && this.#pending.length < 4) this.#pending.push(dir);
	}

	board(width: number, height: number): [number, number] {
		return boardFor(width, height);
	}

	tempo(): number {
		return Math.min(1.8, this.game.params.step_ticks / Math.max(1, this.game.stepTicks));
	}

	draw(
		ctx: CanvasRenderingContext2D,
		w: number,
		h: number,
		alpha: number,
		now: number,
		title: boolean
	): void {
		if (title || !this.game.alive) {
			if (now - this.#lastIdle > 16) {
				this.renderer.step();
				this.#lastIdle = now;
				// The title fox wanders on its own.
				if (title) {
					const g = this.game;
					if (g.tick % 40 === 0) g.turn((g.dir + (g.tick % 80 === 0 ? 1 : 3)) % 4);
					g.step();
				}
			}
		}
		this.#layout = this.renderer.layout(w, h, this.game);
		this.renderer.draw(ctx, w, h, this.game, alpha, now, this.view(), title);
	}

	result() {
		return { score: this.game.score, ticks: this.game.tick, inputs: { turns: this.turns } };
	}

	score(): number {
		return this.game.score;
	}
}
