/**
 * Faza 46 — card chips: "Zreuploadowano" (a re-upload within the badge
 * window) and "Niedostępne" (a missing file). One request for the whole
 * app, kept 5 minutes; a card asks only for its own id (or its series card).
 */
import { browser } from '$app/environment';
import { getSessionCookieClientSide } from '$lib/auth';
import { fetchFileFlags } from './api';

const TTL = 5 * 60_000;

export const fileFlags = $state<{
	reuploaded: Record<string, string>;
	missing: Record<string, true>;
	at: number;
}>({
	reuploaded: {},
	missing: {},
	at: 0
});
let loading: Promise<void> | null = null;

/** Loads the flags (at most every 5 minutes; failures stay quiet). */
export function ensureFileFlags(force = false): Promise<void> {
	if (!browser) return Promise.resolve();
	if (!force && (loading || Date.now() - fileFlags.at < TTL)) return loading ?? Promise.resolve();
	const token = getSessionCookieClientSide();
	if (!token) return Promise.resolve();
	loading = fetchFileFlags(token)
		.then((f) => {
			const reuploaded: Record<string, string> = {};
			for (const r of f.reuploaded) {
				if (!r.reuploaded_at) continue;
				reuploaded[r.id] = r.reuploaded_at;
				// A series card stands for its episodes.
				if (r.series_item_id) reuploaded[r.series_item_id] ??= r.reuploaded_at;
			}
			const missing: Record<string, true> = {};
			for (const id of f.missing) missing[id] = true;
			fileFlags.reuploaded = reuploaded;
			fileFlags.missing = missing;
			fileFlags.at = Date.now();
		})
		.catch(() => {})
		.finally(() => (loading = null));
	return loading;
}

/** The chip of a card: missing wins over re-uploaded. */
export function flagOf(id: string): 'missing' | 'reuploaded' | null {
	if (fileFlags.missing[id]) return 'missing';
	if (fileFlags.reuploaded[id]) return 'reuploaded';
	return null;
}
