/**
 * Faza 38 — the game loop: the rules advance in fixed steps of 1/60 s
 * (the same on 60, 120 and 144 Hz screens), the picture is drawn every
 * frame with `alpha` (0..1) between the last two steps. Pauses itself
 * when the tab is hidden. No allocation per frame.
 */
export const STEP_MS = 1000 / 60;
/** Longest catch-up after a stall (then the game slows down instead). */
const MAX_FRAME_MS = 250;

export interface LoopHooks {
	/** One step of the rules; return `false` to stop stepping (game over). */
	step: () => boolean;
	render: (alpha: number, now: number) => void;
	/** The tab was hidden (auto-pause). */
	onHidden?: () => void;
}

export class GameLoop {
	#hooks: LoopHooks;
	#raf = 0;
	#last = 0;
	#acc = 0;
	#running = false;
	#paused = true;
	#visibility = () => {
		if (document.hidden && !this.#paused) {
			this.pause();
			this.#hooks.onHidden?.();
		}
	};
	#blur = () => this.#visibility();

	constructor(hooks: LoopHooks) {
		this.#hooks = hooks;
		document.addEventListener('visibilitychange', this.#visibility);
		window.addEventListener('blur', this.#blur);
		this.#running = true;
		this.#raf = requestAnimationFrame(this.#frame);
	}

	get paused(): boolean {
		return this.#paused;
	}

	/** Steps run from now on (the picture is drawn either way). */
	play(): void {
		this.#paused = false;
		this.#acc = 0;
		this.#last = performance.now();
	}

	pause(): void {
		this.#paused = true;
	}

	#frame = (now: number) => {
		if (!this.#running) return;
		if (!this.#paused) {
			let dt = now - this.#last;
			if (dt > MAX_FRAME_MS) dt = MAX_FRAME_MS;
			if (dt < 0) dt = 0;
			this.#acc += dt;
			while (this.#acc >= STEP_MS) {
				this.#acc -= STEP_MS;
				if (!this.#hooks.step()) {
					this.#paused = true;
					this.#acc = 0;
					break;
				}
			}
		}
		this.#last = now;
		this.#hooks.render(this.#paused ? 1 : this.#acc / STEP_MS, now);
		this.#raf = requestAnimationFrame(this.#frame);
	};

	dispose(): void {
		this.#running = false;
		cancelAnimationFrame(this.#raf);
		document.removeEventListener('visibilitychange', this.#visibility);
		window.removeEventListener('blur', this.#blur);
	}
}
