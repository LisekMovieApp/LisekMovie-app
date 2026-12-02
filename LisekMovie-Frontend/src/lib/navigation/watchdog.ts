/**
 * Faza 32 — a navigation that never finishes is shown as an error with
 * "Spróbuj ponownie", not left as an empty page. In the HAR case the URL
 * was already the new one when the old page's teardown threw; SvelteKit
 * never mounted the new page and nothing loaded until F5.
 *
 * Pure bookkeeping (tested on its own); `NavigationGuard.svelte` feeds it
 * SvelteKit's navigation events and uncaught errors and shows the result.
 *   begin    — a navigation started (beforeNavigate, not cancelled)
 *   commit   — its data is loaded, the DOM is being swapped (onNavigate)
 *   complete — the new page is on screen (afterNavigate)
 *   error    — an uncaught error happened (window "error")
 * It is stuck when the address bar already shows the new address and
 * either an error arrived and the page did not appear within
 * `afterErrorMs`, or the whole navigation took longer than `limitMs`. A
 * navigation another handler cancelled (unsaved changes) never changes
 * the address, so it is never reported.
 */
export interface WatchdogOptions {
	limitMs?: number;
	afterErrorMs?: number;
}

export class NavigationWatchdog {
	readonly limitMs: number;
	readonly afterErrorMs: number;
	#to: string | null = null;
	#since = 0;
	#committed = false;
	#erroredAt: number | null = null;
	#stuck: string | null = null;

	constructor(options: WatchdogOptions = {}) {
		this.limitMs = options.limitMs ?? 15_000;
		this.afterErrorMs = options.afterErrorMs ?? 1_500;
	}

	begin(to: string, now: number) {
		this.#to = to;
		this.#since = now;
		this.#committed = false;
		this.#erroredAt = null;
		this.#stuck = null;
	}

	commit() {
		if (this.#to) this.#committed = true;
	}

	get committed(): boolean {
		return this.#committed;
	}

	complete() {
		this.#to = null;
		this.#committed = false;
		this.#erroredAt = null;
		this.#stuck = null;
	}

	error(now: number) {
		if (this.#to && this.#erroredAt === null) this.#erroredAt = now;
	}

	/** The address that could not be opened, or null. `href` is the address bar now. */
	check(now: number, href: string): string | null {
		if (this.#stuck || !this.#to) return this.#stuck;
		if (!sameAddress(href, this.#to)) return null;
		const crashed = this.#erroredAt !== null && now - this.#erroredAt >= this.afterErrorMs;
		if (crashed || now - this.#since >= this.limitMs) this.#stuck = this.#to;
		return this.#stuck;
	}

	get pending(): string | null {
		return this.#to;
	}

	dismiss() {
		this.complete();
	}
}

/** Same page address, ignoring the #fragment. */
function sameAddress(a: string, b: string): boolean {
	return a.split('#')[0] === b.split('#')[0];
}
