/**
 * Faza 31 — a list request that does not answer in time is an error the
 * page can show ("the server is not answering, try again"), not an
 * endless skeleton. Before this a request stuck behind the browser's
 * connection limit, a sleeping server or a dropped proxy left the library
 * page loading forever until F5. The timer covers the whole request,
 * headers and body.
 */
export const LIST_TIMEOUT_MS = 20_000;

export class RequestTimeoutError extends Error {
	constructor() {
		super('request_timeout');
	}
}

/** Runs `run` with a signal that aborts after `ms` (or when `outer` aborts). */
export async function withTimeout<T>(run: (signal: AbortSignal) => Promise<T>, ms = LIST_TIMEOUT_MS, outer?: AbortSignal | null): Promise<T> {
	const controller = new AbortController();
	let timedOut = false;
	const timer = setTimeout(() => {
		timedOut = true;
		controller.abort();
	}, ms);
	const forward = () => controller.abort(outer?.reason);
	if (outer?.aborted) forward();
	else outer?.addEventListener('abort', forward, { once: true });
	try {
		return await run(controller.signal);
	} catch (error) {
		if (timedOut) throw new RequestTimeoutError();
		throw error;
	} finally {
		clearTimeout(timer);
		outer?.removeEventListener('abort', forward);
	}
}

/** `fetch` + reading the body under one time limit; GET only (writes keep their own pace). */
export function timedFetch<T>(input: string, init: RequestInit, read: (response: Response) => Promise<T>, ms = LIST_TIMEOUT_MS): Promise<T> {
	const method = (init.method ?? 'GET').toUpperCase();
	if (method !== 'GET' || init.keepalive) return fetch(input, init).then(read);
	return withTimeout(async (signal) => read(await fetch(input, { ...init, signal })), ms, init.signal);
}

/** Which message a failed list shows. */
export function listErrorKey(error: unknown): 'common.request_timeout' | 'common.load_failed' {
	return error instanceof RequestTimeoutError ? 'common.request_timeout' : 'common.load_failed';
}
