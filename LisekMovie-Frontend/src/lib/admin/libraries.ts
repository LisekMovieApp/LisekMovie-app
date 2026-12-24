// Client-side calls for the Admin Panel's libraries tab
// (`/api/admin/libraries/*` on the backend). Same split as `providers.ts`:
// pure request-shape logic here, unit-tested without rendering Svelte.

import type { components } from '$lib/api/schema';
import { buildAuthHeader } from '$lib/auth';
import { assertOk } from './api';

/** Faza 20: `live_tv` — channels from an M3U list, no folders. */
export type LibraryType = 'movies' | 'tv_shows' | 'concerts' | 'music' | 'audiobooks' | 'ebooks' | 'live_tv';

export interface Library {
	id: string;
	name: string;
	library_type: LibraryType;
	sort_order: number;
	root_paths: string[];
	/** Whether a metadata match's poster/backdrop are written directly next
	 * to the video file rather than only into the
	 * server's own local cache. Defaults to `true` server-side; see
	 * `AddLibraryModal`'s checkbox for where an admin can turn it off. */
	save_metadata_in_media_folder: boolean;
	/** Faza 28: a short line under the name, or null. */
	subtitle?: string | null;
	subtitle_in_nav?: boolean;
	/** Faza 51: how new items are dated. */
	added_date?: AddedDate;
	/** Faza 29: items in the library's own table (the list only). */
	item_count?: number;
}

/** Faza 51: the date a new item gets: `auto` (the file's date in the first
 * scan, the moment of the scan later), always the `file`'s, or always the
 * moment a `scan` found it. */
export type AddedDate = 'auto' | 'file' | 'scan';

/** A background scan (`/api/admin/scan-jobs`). Generated from the
 * backend's OpenAPI document (`npm run gen:api`), so a renamed or retyped
 * field fails `npm run check` instead of a request at runtime. */
export type ScanJob = components['schemas']['ScanJob'];
export type ScanStatus = components['schemas']['ScanStatus'];
export type ScanPhase = components['schemas']['ScanPhase'];

/** The counters the libraries tab shows once a scan completes.
 * `metadata_matched` is `0` whenever no provider has both an API key set
 * and its "Enabled" toggle on; `images_saved` lower than
 * `movies_found + episodes_found` alongside `0` matches is the signal to
 * check the provider's API key, not a scanner bug. */
export type ScanSummary = Pick<
	ScanJob,
	'movies_found' | 'episodes_found' | 'unrecognized' | 'metadata_matched' | 'images_saved'
>;

export function isScanFinished(job: ScanJob): boolean {
	return job.status === 'completed' || job.status === 'failed' || job.status === 'cancelled';
}

export async function fetchLibraries(token: string): Promise<Library[]> {
	const response = await fetch('/api/admin/libraries', { headers: buildAuthHeader(token) });
	await assertOk(response);
	return (await response.json()) as Library[];
}

export async function createLibrary(
	token: string,
	name: string,
	libraryType: LibraryType,
	rootPaths: string[],
	saveMetadataInMediaFolder: boolean = true,
	liveTv: { m3u_url: string; xmltv_url: string | null } | null = null,
	subtitle: { subtitle: string | null; subtitle_in_nav: boolean } | null = null
): Promise<Library> {
	const response = await fetch('/api/admin/libraries', {
		method: 'POST',
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify({
			name,
			library_type: libraryType,
			root_paths: rootPaths,
			save_metadata_in_media_folder: saveMetadataInMediaFolder,
			...(liveTv ?? {}),
			...(subtitle ?? {})
		})
	});
	await assertOk(response);
	return (await response.json()) as Library;
}

/** Faza 25: what the "Edytuj" modal changes; fields left out stay. */
export interface LibraryChanges {
	name?: string;
	root_paths?: string[];
	save_metadata_in_media_folder?: boolean;
	/** Faza 28: "" clears it. */
	subtitle?: string;
	subtitle_in_nav?: boolean;
	/** Faza 51: for items scans add from now on. */
	added_date?: AddedDate;
}

export interface LibraryUpdateResult {
	library: Library;
	/** Items that left the library with a removed folder (files stay). */
	removed_items: number;
	/** Folders the server cannot see right now (saved anyway). */
	missing_paths: string[];
}

export async function updateLibrary(
	token: string,
	libraryId: string,
	changes: LibraryChanges
): Promise<LibraryUpdateResult> {
	const response = await fetch(`/api/admin/libraries/${encodeURIComponent(libraryId)}`, {
		method: 'PUT',
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify(changes)
	});
	await assertOk(response);
	return (await response.json()) as LibraryUpdateResult;
}

/** Faza 25: a folder as typed — trimmed, an absolute path (`/mnt/…`,
 * `D:\…`, `\\nas\…`), without a trailing separator. `null`: not usable. */
export function normalizeRoot(path: string): string | null {
	let value = path.trim();
	if (!value) return null;
	const drive = /^[A-Za-z]:[\\/]/.test(value);
	if (!(value.startsWith('/') || value.startsWith('\\\\') || drive)) return null;
	const minimum = drive ? 3 : 1;
	while (value.length > minimum && /[\\/]$/.test(value)) value = value.slice(0, -1);
	return value;
}

/** Folders that were in `before` and are not in `after`. */
export function removedRoots(before: string[], after: string[]): string[] {
	const kept = new Set(after.map((p) => normalizeRoot(p) ?? p));
	return before.filter((p) => !kept.has(normalizeRoot(p) ?? p));
}

export async function deleteLibrary(token: string, libraryId: string): Promise<void> {
	const response = await fetch(`/api/admin/libraries/${encodeURIComponent(libraryId)}`, {
		method: 'DELETE',
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
}

/** Queues a scan; the server answers 202 with the job right away (or the
 * scan already pending for this library). */
export async function startScan(token: string, libraryId: string): Promise<ScanJob> {
	const response = await fetch(`/api/admin/libraries/${encodeURIComponent(libraryId)}/scan`, {
		method: 'POST',
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
	return (await response.json()) as ScanJob;
}

/** Faza 51: stops a scan at its next step; what it saved stays. */
export async function cancelScan(token: string, jobId: string): Promise<void> {
	const response = await fetch(`/api/admin/scan-jobs/${encodeURIComponent(jobId)}/cancel`, {
		method: 'POST',
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
}

/** Faza 51: dates the items a library has again; how many changed. */
export async function recalculateDates(
	token: string,
	libraryId: string,
	source: 'file' | 'scan'
): Promise<number> {
	const response = await fetch(`/api/admin/libraries/${encodeURIComponent(libraryId)}/dates`, {
		method: 'POST',
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify({ source })
	});
	await assertOk(response);
	return ((await response.json()) as { changed: number }).changed;
}

export async function fetchScanJob(token: string, jobId: string): Promise<ScanJob> {
	const response = await fetch(`/api/admin/scan-jobs/${encodeURIComponent(jobId)}`, {
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
	return (await response.json()) as ScanJob;
}

/** The most recent scans across all libraries, newest first. */
export async function fetchScanJobs(token: string): Promise<ScanJob[]> {
	const response = await fetch('/api/admin/scan-jobs', { headers: buildAuthHeader(token) });
	await assertOk(response);
	return (await response.json()) as ScanJob[];
}

export interface WatchOptions {
	/** Fallback poll interval. Live updates come over the WebSocket; the
	 * poll covers a socket that is unavailable or missed an event. */
	pollMs?: number;
	/** Injection point for tests; `null` disables the socket. */
	createSocket?: ((url: string) => WebSocket) | null;
}

export interface ScanWatch {
	/** Resolves with the finished job (completed or failed). */
	done: Promise<ScanJob>;
	stop(): void;
}

/**
 * Follows a scan until it finishes: `scan_progress` events from
 * `/api/notifications/socket` (admin sockets only) for live progress, plus a
 * slow poll of `GET /api/admin/scan-jobs/{id}` as a fallback.
 */
export function watchScanJob(
	token: string,
	job: ScanJob,
	onUpdate: (job: ScanJob) => void,
	options: WatchOptions = {}
): ScanWatch {
	const pollMs = options.pollMs ?? 3000;
	const createSocket =
		options.createSocket === undefined ? defaultSocketFactory() : options.createSocket;
	let stopped = false;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let socket: WebSocket | undefined;
	let latest = job;
	let finish: (job: ScanJob) => void = () => {};
	const done = new Promise<ScanJob>((resolve) => (finish = resolve));

	function stop() {
		stopped = true;
		clearTimeout(timer);
		socket?.close();
	}

	function update(next: ScanJob) {
		if (stopped || next.id !== job.id) return;
		latest = next;
		onUpdate(next);
		if (isScanFinished(next)) {
			stop();
			finish(next);
		}
	}

	async function poll() {
		if (stopped) return;
		try {
			update(await fetchScanJob(token, job.id));
		} catch {
			// Transient; the next poll retries.
		}
		if (!stopped) timer = setTimeout(poll, pollMs);
	}

	if (createSocket && typeof window !== 'undefined') {
		try {
			const url = new URL('/api/notifications/socket', window.location.href);
			url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
			socket = createSocket(url.toString());
			const current = socket;
			current.onopen = () => current.send(JSON.stringify({ token }));
			current.onmessage = (event) => {
				try {
					const data = JSON.parse(String(event.data));
					if (data?.type === 'scan_progress' && data.job) update(data.job as ScanJob);
				} catch {
					// Ignore malformed frames.
				}
			};
		} catch {
			socket = undefined;
		}
	}

	if (isScanFinished(latest)) {
		update(latest);
	} else {
		timer = setTimeout(poll, pollMs);
	}
	return { done, stop };
}

function defaultSocketFactory(): ((url: string) => WebSocket) | null {
	return typeof WebSocket === 'undefined' ? null : (url) => new WebSocket(url);
}

/** Queues a scan and resolves with its summary once it finishes;
 * `onProgress` receives every update in between. Rejects when the scan
 * fails. */
export async function scanLibrary(
	token: string,
	libraryId: string,
	onProgress: (job: ScanJob) => void = () => {},
	options: WatchOptions = {}
): Promise<ScanJob> {
	const job = await startScan(token, libraryId);
	onProgress(job);
	const finished = await watchScanJob(token, job, onProgress, options).done;
	if (finished.status === 'failed') throw new Error(finished.error ?? 'scan_failed');
	return finished;
}

/** Nudges one library up or down in the shared `sort_order` — the "W
 * górę"/"W dół" buttons on the libraries tab (Runda 9). Swaps with the
 * immediate neighbor server-side (see `lisek_db::move_library`'s doc
 * comment); the caller re-fetches the list afterwards rather than trying to
 * reorder its local copy, so it can never drift from what the backend
 * actually did. */
export async function moveLibrary(
	token: string,
	libraryId: string,
	direction: 'up' | 'down'
): Promise<void> {
	const response = await fetch(`/api/admin/libraries/${encodeURIComponent(libraryId)}/reorder`, {
		method: 'PUT',
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify({ direction })
	});
	await assertOk(response);
}
