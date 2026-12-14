/**
 * Faza 38 — Flappy Fox for the game stage: the rules (`sim.ts`) with the
 * player's flaps recorded for the server's replay, and the picture.
 */
import type { GameDriver } from '../ui/GameStage.svelte';
import type { Action } from '../engine/input';
import type { RunResponse } from '../engine/api';
import { FP, Flappy, type FlappyParams } from './sim';
import { FlappyRenderer, type FlappyView } from './render';

/** The look of the title screen (the real parameters come with the ticket). */
const TITLE: FlappyParams = {
	gravity: 112,
	flap: -2000,
	max_fall: 3000,
	speed: 900,
	speed_step: 4,
	speed_max: 1150,
	gap: 175,
	spacing: 290,
	max_shift: 170,
	move_amp_min: 0,
	move_amp_max: 0,
	move_period_min: 0,
	move_period_max: 0,
	wind_percent: 0,
	wind_period: 0
};

export class FlappyDriver implements GameDriver {
	game = new Flappy(TITLE, false, 1);
	renderer = new FlappyRenderer();
	flaps: number[] = [];
	#pending = false;
	#lastIdle = 0;
	sound?: GameDriver['sound'];
	/** Read every frame (settings may change while playing). */
	view: () => FlappyView;

	/** Faza 39: a still scene of obstacles (screenshots of the art: `?preview=`). */
	#preview: { theme: string } | null = null;

	preview(theme: string, level: string): void {
		const moving = level === 'hard' || level === 'nightmare';
		const wind = level === 'nightmare';
		this.game = new Flappy(
			{
				...TITLE,
				gap: wind ? 150 : moving ? 160 : 175,
				move_amp_min: moving ? 20 : 0,
				move_amp_max: moving ? 40 : 0,
				move_period_min: moving ? 180 : 0,
				move_period_max: moving ? 240 : 0,
				wind_percent: wind ? 5 : 0,
				wind_period: wind ? 300 : 0
			},
			false,
			7
		);
		for (const o of this.game.obstacles) o.x -= 400 * FP;
		const near = this.game.obstacles[0];
		this.game.y = this.game.prevY = near.center;
		this.#preview = { theme };
	}

	constructor(view: () => FlappyView) {
		this.view = view;
	}

	start(run: RunResponse): void {
		this.#preview = null;
		const p = run.params;
		if (p.game !== 'flappy-fox') throw new Error('not a Flappy Fox ticket');
		this.game = new Flappy(p.params as FlappyParams, p.extended, run.seed);
		this.flaps = [];
		this.renderer.particles.clear();
		// The first flap lifts the fox off as the game starts.
		this.#pending = true;
	}

	step(): boolean {
		const flap = this.#pending;
		this.#pending = false;
		if (flap) this.flaps.push(this.game.tick);
		const alive = this.game.step(flap);
		const ev = this.game.events;
		if (flap) this.sound?.('flap');
		if (ev.passed) this.sound?.('point');
		if (ev.coin) this.sound?.('coin', Math.min(this.game.coins % 8, 7));
		if (ev.power) this.sound?.('power');
		if (ev.shieldBroke) this.sound?.('shield');
		if (!alive) this.sound?.('hit');
		this.renderer.effects(this.game, flap);
		this.renderer.step();
		return alive;
	}

	action(a: Action): void {
		if (a === 'flap' || a === 'up') this.#pending = true;
	}

	touch(): void {
		this.#pending = true;
	}

	draw(
		ctx: CanvasRenderingContext2D,
		w: number,
		h: number,
		alpha: number,
		now: number,
		title: boolean
	): void {
		const playing = !title && this.game.alive;
		if (!playing) {
			// Particles keep moving on the title and game-over screens.
			if (now - this.#lastIdle > 16) {
				this.renderer.step();
				this.#lastIdle = now;
			}
		}
		if (this.#preview) {
			this.renderer.draw(ctx, w, h, this.game, 1, now, {
				...this.view(),
				theme: this.#preview.theme,
				title: false
			});
			return;
		}
		this.renderer.draw(ctx, w, h, this.game, alpha, now, { ...this.view(), title });
	}

	result() {
		return { score: this.game.score, ticks: this.game.tick, inputs: { flaps: this.flaps } };
	}

	score(): number {
		return this.game.score;
	}
}
