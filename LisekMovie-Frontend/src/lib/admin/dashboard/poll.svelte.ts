/**
 * Faza 43 — one tile's data: loads once, then again every `every` ms while
 * the page is visible; after a failure it waits longer each time (backoff,
 * up to 60 s) and keeps the last good data. `retry()` asks at once.
 * `stop()` ends it (the page calls it on teardown, through `safeCall`).
 */
import { errorKey } from './api';

export class Poll<T> {
	data = $state<T | null>(null);
	loading = $state(true);
	error = $state<string | null>(null);
	#timer: ReturnType<typeof setTimeout> | undefined;
	#failures = 0;
	#stopped = false;
	#running = false;
	#visibility = () => {
		if (document.visibilityState === 'visible') this.retry();
	};

	constructor(
		private readonly load: () => Promise<T>,
		private readonly every: number | null
	) {}

	start(): this {
		this.#stopped = false;
		if (typeof document !== 'undefined')
			document.addEventListener('visibilitychange', this.#visibility);
		void this.#tick();
		return this;
	}

	retry() {
		clearTimeout(this.#timer);
		void this.#tick();
	}

	stop() {
		this.#stopped = true;
		clearTimeout(this.#timer);
		if (typeof document !== 'undefined')
			document.removeEventListener('visibilitychange', this.#visibility);
	}

	async #tick() {
		if (this.#stopped || this.#running) return;
		this.#running = true;
		try {
			const value = await this.load();
			if (this.#stopped) return;
			this.data = value;
			this.error = null;
			this.#failures = 0;
		} catch (e) {
			if (this.#stopped) return;
			this.#failures += 1;
			// The last good data stays; the error shows only without any.
			if (this.data === null) this.error = errorKey(e);
		} finally {
			this.#running = false;
			this.loading = false;
		}
		this.#schedule();
	}

	#schedule() {
		if (this.#stopped || this.every === null) return;
		const hidden = typeof document !== 'undefined' && document.visibilityState === 'hidden';
		if (hidden) return;
		const wait = Math.min(60_000, this.every * 2 ** Math.min(this.#failures, 4));
		this.#timer = setTimeout(() => void this.#tick(), wait);
	}
}
