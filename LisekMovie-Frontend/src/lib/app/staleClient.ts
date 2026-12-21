/**
 * Faza 47 — a tab left open on an older version of the app.
 *
 * After a server update the files of the old build (`/_app/immutable/…`,
 * with a hash in the name) are gone, so the next page this tab opens fails
 * with "Failed to fetch dynamically imported module" (Chrome), "error
 * loading dynamically imported module" (Firefox) or "Importing a module
 * script failed" (Safari). That is not an error of the app: the tab only
 * needs the new version.
 *
 * The same happens when the click comes while the update restarts the web
 * app (nothing answers for a few seconds): SvelteKit then cannot ask
 * `/_app/version.json` either and shows its bare "500 Internal Error" page,
 * for good. That is the case behind the report of 21.12.2026.
 *
 * - `isChunkLoadError` recognises the browsers' messages;
 *   `isNetworkError` a request that got no answer at all.
 * - `recoverFromChunkError` asks the server which version it runs
 *   (`/_app/version.json`), waiting (with a banner) while it does not
 *   answer. It logs a "stale_client" INFO line (or an error when the
 *   server ran this very version all along, so the file should be there),
 *   then opens the target address once with a full page load. Never twice
 *   in a minute for the same file: then the banner says so instead.
 * - Nothing reloads while someone watches, listens, plays a game or has
 *   unsaved changes (`holdBusy`): the banner waits for a click.
 * - `loadModule` wraps the app's own dynamic imports (pdf.js, epub.js).
 */
import { version } from '$app/environment';
import { reportClientError } from '$lib/logs/clientLog';
import { staleState } from './staleState.svelte';

const PATTERNS = [
	/failed to fetch dynamically imported module/i,
	/error loading dynamically imported module/i,
	/importing a module script failed/i,
	/unable to preload css/i,
	/is not a valid javascript mime type/i,
	/loading (?:css )?chunk [\w-]+ failed/i
];

function textOf(error: unknown): string {
	if (error instanceof Error) return `${error.name}: ${error.message}`;
	if (typeof error === 'string') return error;
	if (error && typeof error === 'object' && 'message' in error) return String((error as { message: unknown }).message);
	return '';
}

/** A browser's "the module file did not load" error. */
export function isChunkLoadError(error: unknown): boolean {
	const text = textOf(error);
	return text !== '' && PATTERNS.some((p) => p.test(text));
}

const NETWORK = [/^typeerror: failed to fetch$/i, /networkerror when attempting to fetch resource/i, /^typeerror: load failed$/i, /network request failed/i];

/** A request that got no answer (the server is restarting, the network dropped). */
export function isNetworkError(error: unknown): boolean {
	const text = textOf(error);
	return text !== '' && NETWORK.some((p) => p.test(text.trim()));
}

/** The address of the file that failed, when the message names it. */
export function chunkUrl(error: unknown): string | null {
	const match = /(https?:\/\/[^\s'"]+|\/_app\/[^\s'"]+)/.exec(textOf(error));
	return match ? match[1].replace(/[).,]+$/, '') : null;
}

// --- Busy: no automatic reload ------------------------------------------------------------------

const holds = new Map<symbol, string>();

/** Marks the tab busy (unsaved changes, a game) until the returned function runs. */
export function holdBusy(reason: string): () => void {
	const key = Symbol(reason);
	holds.set(key, reason);
	return () => holds.delete(key);
}

/** Why the tab must not reload now, or null. */
export function busyReason(doc: Document | undefined = typeof document === 'undefined' ? undefined : document): string | null {
	const held = holds.values().next();
	if (!held.done) return held.value;
	if (doc) {
		for (const media of Array.from(doc.querySelectorAll<HTMLMediaElement>('video, audio'))) {
			if (!media.paused && !media.ended) return 'playing';
		}
	}
	return null;
}

// --- Once a minute per file ---------------------------------------------------------------------

export const RELOAD_KEY = 'lisek:stale-reload';
export const RELOAD_WINDOW_MS = 60_000;

function storage(): Storage | null {
	try {
		return typeof sessionStorage === 'undefined' ? null : sessionStorage;
	} catch {
		return null;
	}
}

/**
 * Whether this tab may reload itself now for `resource` (and remembers that
 * it did). False when it already reloaded for the same file within a minute:
 * the reload did not help, so it must not loop.
 */
export function mayReload(resource: string, now = Date.now(), store: Storage | null = storage()): boolean {
	if (!store) return true;
	try {
		const raw = store.getItem(RELOAD_KEY);
		const last = raw ? (JSON.parse(raw) as { at?: number; resource?: string }) : null;
		if (last && last.resource === resource && typeof last.at === 'number' && now - last.at < RELOAD_WINDOW_MS) return false;
		store.setItem(RELOAD_KEY, JSON.stringify({ at: now, resource }));
	} catch {
		// Not remembered: still at most one reload per page load (below).
	}
	return true;
}

// --- The server's version ------------------------------------------------------------------------

/** The version the server runs now (`/_app/version.json`), or null when it does not answer. */
export async function serverVersion(fetchImpl: typeof fetch = fetch): Promise<string | null> {
	try {
		const response = await fetchImpl('/_app/version.json', { cache: 'no-store', headers: { 'cache-control': 'no-cache' } });
		if (!response.ok) return null;
		const body = (await response.json()) as { version?: unknown };
		return typeof body.version === 'string' ? body.version : null;
	} catch {
		return null;
	}
}

export interface RecoverDeps {
	fetch?: typeof fetch;
	assign?: (url: string) => void;
	now?: number;
	store?: Storage | null;
	doc?: Document;
	clientVersion?: string;
	/** How long to wait for a server that does not answer (ms). */
	waitMs?: number;
	/** Pause between two questions (ms). */
	stepMs?: number;
	sleep?: (ms: number) => Promise<void>;
}

let reloading = false;
/** The address of the navigation under way (a redirect inside it keeps it). */
let pending: { url: string; at: number } | null = null;
const PENDING_MS = 20_000;

/**
 * Called by the navigation guard: where the user is going (null once a
 * page is on screen). The first address of a chain wins: a redirect on the
 * way (the sign-in guard while the server is down) does not replace it. A
 * navigation cancelled by "unsaved changes" ages out after 20 s.
 */
export function notePendingNavigation(url: string | null, now = Date.now()): void {
	if (url === null) pending = null;
	else if (!pending || now - pending.at > PENDING_MS) pending = { url, at: now };
}
let recovering: Promise<string> | null = null;

/** Tests: forget that a reload is under way. */
export function resetRecovery(): void {
	reloading = false;
	recovering = null;
	pending = null;
	staleState.mode = null;
	staleState.detail = '';
	staleState.target = '';
}

const pause = (ms: number) => new Promise<void>((ok) => setTimeout(ok, ms));

/**
 * A module of the app did not load (or a navigation got no answer).
 * `target` is the address the user was going to: a reload opens it, not
 * the page they came from. Returns what happened (tests).
 */
export function recoverFromChunkError(
	error: unknown,
	target: string,
	deps: RecoverDeps = {}
): Promise<'reload' | 'banner' | 'failed' | 'ignored'> {
	if (reloading || recovering) return Promise.resolve('ignored');
	const run = recover(error, target, deps).finally(() => (recovering = null));
	recovering = run;
	return run;
}

async function recover(error: unknown, requested: string, deps: RecoverDeps): Promise<'reload' | 'banner' | 'failed' | 'ignored'> {
	// The page the user asked for, even when the failure came from a redirect on the way.
	const target = pending && Date.now() - pending.at <= PENDING_MS ? pending.url : requested;
	const resource = chunkUrl(error) ?? target;
	const client = deps.clientVersion ?? version;
	staleState.target = target;
	staleState.detail = resource;
	let server = await serverVersion(deps.fetch);
	const answeredAtOnce = server !== null;
	if (server === null) {
		// Nothing answers: most likely the update is restarting the app.
		staleState.mode = 'waiting';
		const deadline = (deps.now ?? Date.now()) + (deps.waitMs ?? 120_000);
		const step = deps.stepMs ?? 2_000;
		let clock = deps.now ?? Date.now();
		while (server === null && clock < deadline) {
			await (deps.sleep ?? pause)(step);
			clock += step;
			server = await serverVersion(deps.fetch);
		}
		if (server === null) {
			staleState.mode = 'failed';
			return 'failed';
		}
	}
	const stale = server !== client || !answeredAtOnce;
	if (stale) {
		// Not an error of the app: the server was updated (or restarted) under this tab.
		reportClientError(
			{
				level: 'info',
				kind: 'stale_client',
				message: `Stale tab after a server update: ${resource} (client ${client}, server ${server}${answeredAtOnce ? '' : ', the server was restarting'})`,
				url: target
			},
			deps.fetch
		);
	} else {
		reportClientError(
			{
				level: 'error',
				kind: 'chunk_load',
				message: `${textOf(error) || 'A module did not load'} (version ${client})`,
				url: target
			},
			deps.fetch
		);
	}
	const busy = busyReason(deps.doc);
	if (busy) {
		staleState.mode = 'update';
		return 'banner';
	}
	if (!mayReload(resource, deps.now, deps.store === undefined ? storage() : deps.store)) {
		staleState.mode = 'failed';
		return 'failed';
	}
	reloading = true;
	(deps.assign ?? ((url: string) => location.assign(url)))(target);
	return 'reload';
}

/**
 * The app's own dynamic imports: a failure from a stale tab starts the same
 * recovery; the error still reaches the caller (its own error state).
 */
export async function loadModule<T>(load: () => Promise<T>): Promise<T> {
	try {
		return await load();
	} catch (error) {
		if (isChunkLoadError(error) && typeof location !== 'undefined') void recoverFromChunkError(error, location.href);
		throw error;
	}
}
