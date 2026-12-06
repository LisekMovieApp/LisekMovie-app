/**
 * Faza 35 — one section's data: loading, the error (an i18n key) and
 * the answer of the newest request only (an older, slower answer for a
 * previous filter never overwrites a newer one).
 */
import { RequestTimeoutError } from '$lib/net/timeout';
import { StatsError } from './api';

export function errorKey(error: unknown): string {
	if (error instanceof RequestTimeoutError) return 'analytics.errors.timeout';
	if (error instanceof StatsError) {
		if (error.status === 403 || error.status === 401) return 'analytics.errors.forbidden';
		if (error.code === 'invalid_range') return 'analytics.errors.invalid_range';
		if (error.status === 400) return 'analytics.errors.invalid_filter';
	}
	return 'analytics.errors.failed';
}

export class Loader<T> {
	data = $state<T | null>(null);
	loading = $state(false);
	error = $state<string | null>(null);
	#seq = 0;
	#last = '';
	#run: (query: string) => Promise<T>;

	constructor(run: (query: string) => Promise<T>) {
		this.#run = run;
	}

	async load(query: string): Promise<void> {
		const mine = ++this.#seq;
		this.#last = query;
		this.loading = true;
		this.error = null;
		try {
			const data = await this.#run(query);
			if (mine === this.#seq) this.data = data;
		} catch (error) {
			if (mine === this.#seq) this.error = errorKey(error);
		} finally {
			if (mine === this.#seq) this.loading = false;
		}
	}

	retry = () => this.load(this.#last);
}
