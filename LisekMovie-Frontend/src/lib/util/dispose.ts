/**
 * Faza 32 — tearing a component down must never throw. A throw in an
 * `$effect`/`onMount` cleanup runs inside Svelte's teardown of the old
 * page, and SvelteKit's navigation to the new page stops halfway: the URL
 * is already the new one, nothing loads, only F5 helps. That is what the
 * PDF reader did ("i?.destroy is not a function", pdf.js 6 has no
 * `PDFDocumentProxy.destroy`).
 *
 * `safeCall` runs one step and turns a throw (or a rejected promise) into
 * a console warning; `safeDispose` calls the first of the named methods
 * that the object really has; `createCleanupStack` collects the steps of
 * one component and runs them once, newest first.
 */

function warn(what: string, error: unknown) {
	console.warn(`[lisek] cleanup failed: ${what}`, error);
}

/** Runs `fn`; a throw or a rejected promise only warns. */
export function safeCall(what: string, fn: () => unknown): void {
	try {
		const result = fn();
		if (result && typeof (result as PromiseLike<unknown>).then === 'function') {
			(result as Promise<unknown>).then(undefined, (error: unknown) => warn(what, error));
		}
	} catch (error) {
		warn(what, error);
	}
}

/** Calls the first method of `methods` that `target` has (destroy, cancel, ...). */
export function safeDispose(target: unknown, ...methods: string[]): void {
	if (target === null || target === undefined) return;
	const names = methods.length > 0 ? methods : ['destroy'];
	for (const name of names) {
		const method = (target as Record<string, unknown>)[name];
		if (typeof method === 'function') {
			safeCall(name, () => (method as () => unknown).call(target));
			return;
		}
	}
}

export interface CleanupStack {
	/** Adds a step; returns it so it can be run early (still once). */
	add(what: string, fn: () => unknown): () => void;
	/** Runs every step once, newest first; later calls do nothing. */
	run(): void;
	readonly done: boolean;
}

export function createCleanupStack(): CleanupStack {
	const steps: { what: string; fn: () => unknown; ran: boolean }[] = [];
	let done = false;
	return {
		add(what, fn) {
			const step = { what, fn, ran: false };
			const once = () => {
				if (step.ran) return;
				step.ran = true;
				safeCall(what, fn);
			};
			if (done) once();
			else steps.push(step);
			return once;
		},
		run() {
			if (done) return;
			done = true;
			for (let i = steps.length - 1; i >= 0; i--) {
				const step = steps[i];
				if (step.ran) continue;
				step.ran = true;
				safeCall(step.what, step.fn);
			}
		},
		get done() {
			return done;
		}
	};
}
