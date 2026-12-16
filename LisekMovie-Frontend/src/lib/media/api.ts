// Client-side calls for the home page's feed (`GET /api/home`) and a single
// item's own public detail (`GET /api/media/{id}`) — the latter added so a
// direct-linked or older item (not necessarily among the handful of rows
// the home feed returns) can still be fetched on its own for the Detail
// View. See `lisek-server/src/media.rs` for the exact response shapes both
// mirror — both endpoints return the same `MediaItemResponse` shape.

import { timedFetch } from '$lib/net/timeout';
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';

export interface MediaItem {
	id: string;
	/**
	 * Runda 8: `'episode'` no longer appears here — the backend never hands
	 * one back on its own any more (see `lisek_db`'s `home_candidates` CTE
	 * doc comment). `'series'` is new: a whole TV show, represented by one
	 * of its episodes under the hood, but never distinguishable from that
	 * on the frontend's side — `year`/`season`/`episode` are always `null`
	 * for it (a show has no single year or episode number of its own), and
	 * `id` is what `fetchSeriesSeasons` below takes to load its "Sezony".
	 */
	item_type: 'movie' | 'series' | 'collection';
	title: string;
	year: number | null;
	overview: string | null;
	season: number | null;
	episode: number | null;
	/** Path only (`/api/media/{id}/poster`), not yet usable as an `<img
	 * src>` on its own — this app's session token travels in a header,
	 * which an `<img>` tag can't attach, so every render site appends
	 * `?token=...` itself via `imageUrl` below rather than baking one
	 * fixed token into a value cached in `feed`. */
	poster_url: string;
	backdrop_url: string;
	/** Same "path only" contract as `poster_url`/`backdrop_url` above.
	 * Present for every item, but many won't have a real logo image behind
	 * it — the Detail View and `HeroBanner` both handle a failed load by
	 * falling back to the plain text title, the same `<img onerror>` idiom
	 * `HeroBanner` already uses for a missing backdrop. */
	logo_url: string;
	/** Set for a `'series'` card (see `lisek_db::classify_series_badge`'s doc
	 * comment for what each `new_*` value means and the documented,
	 * arbitrary 7-day window it's based on), or for a `'movie'` card added
	 * within that same window (`'new_movie'`, Runda 9 — see
	 * `lisek-server::media::is_recently_added`). `null` for anything the
	 * Detail View's own `fetchMediaDetail` returns — the backend only
	 * computes a badge for browse-card rows (the home feed, and as of
	 * Runda 9 `fetchLibraryItems`'s grid too — see
	 * `MediaItemResponse::badge`'s own doc comment). */
	badge: 'new_series' | 'new_season' | 'new_episodes' | 'new_movie' | null;
	/** Faza 6, `'collection'` cards only (`item_type`): how many of the
	 * collection's films the card stands for. Its artwork URLs point at
	 * `/api/collections/{id}/...` and the card links to `/collection/[id]`. */
	item_count?: number | null;
	/** Detail view only: minimum viewer age (parental controls) and the
	 * certification it comes from ("PG-13", "FSK 12"). A rating an
	 * administrator set by hand has no certification. */
	age_rating?: number | null;
	certification?: string | null;
}

/** One season of a `'series'` item, as `fetchSeriesSeasons` returns it —
 * mirrors `lisek-server`'s `SeriesSeasonResponse`/`SeriesEpisodeResponse`.
 * Deliberately thin: see `lisek_db::list_series_seasons`'s doc comment for
 * exactly why an episode here carries no title/thumbnail/runtime/overview
 * of its own — none of that exists anywhere in this app yet, and this type
 * only carries what's real. */
export interface SeriesSeason {
	season: number;
	episodes: SeriesEpisode[];
}

export interface SeriesEpisode {
	id: string;
	episode: number;
	/** Set only for a multi-episode file recognized as a range at scan
	 * time (e.g. a file matching `S01E01-E02`). */
	end_episode: number | null;
	poster_url: string;
	backdrop_url: string;
}

export interface HomeFeed {
	hero: MediaItem | null;
	recently_added: MediaItem[];
	top10: MediaItem[];
	recommended: MediaItem[];
	popular: MediaItem[];
}

export async function fetchHomeFeed(token: string): Promise<HomeFeed> {
	const response = await fetch('/api/home', { headers: buildAuthHeader(token) });
	if (!response.ok) {
		throw new Error(`GET /api/home failed with status ${response.status}`);
	}
	return (await response.json()) as HomeFeed;
}

/** One library as the Navbar/`/library/[id]` grid see it — deliberately
 * thinner than `$lib/admin/libraries`' own `Library`: no `root_paths` or
 * `save_metadata_in_media_folder`, since those are admin-only concerns the
 * public `GET /api/libraries` never sends to begin with (Runda 9 — see
 * `lisek-server::media::PublicLibraryResponse`'s doc comment). */
export interface LibrarySummary {
	id: string;
	name: string;
	library_type: 'movies' | 'tv_shows' | 'concerts' | 'music' | 'audiobooks' | 'ebooks' | 'live_tv';
	/** Faza 28: a short line under the name, or null. */
	subtitle?: string | null;
	/** Whether the side navigation shows the subtitle. */
	subtitle_in_nav?: boolean;
}

/** The Navbar's own data source (Runda 9): every configured library, in the
 * admin's shared display order — same `ORDER BY sort_order, name` the
 * Admin Panel's own library list already uses, so the two can never
 * disagree about which library comes first. Called once, client-side, from
 * `Navbar.svelte`'s own `onMount` — see that component's top comment for
 * why a failed fetch here just leaves the static nav items showing rather
 * than breaking the whole bar. */
export async function fetchLibraries(token: string): Promise<LibrarySummary[]> {
	const response = await fetch('/api/libraries', { headers: buildAuthHeader(token) });
	if (!response.ok) {
		throw new Error(`GET /api/libraries failed with status ${response.status}`);
	}
	return (await response.json()) as LibrarySummary[];
}

/** How `LibraryAllSection`'s "all items" grid can be ordered (Runda 10) —
 * mirrors `lisek_db::LibrarySort`'s three variants one-for-one; the raw
 * strings are exactly what `?sort=` expects (see
 * `lisek-server::media::parse_library_sort`). */
export type LibrarySort = 'title_asc' | 'title_desc' | 'recent';

export interface FetchLibraryItemsOptions {
	/** 1-based; omitted defaults to page 1 on the backend. */
	page?: number;
	sort?: LibrarySort;
	/** A single letter (any case — the backend uppercases it); omitted or
	 * invalid means "no filter". */
	letter?: string;
	/** Faza 6: show the films of each collection (two or more here) as
	 * one `'collection'` card. Ignored by the backend with a letter. */
	groupCollections?: boolean;
	/** Faza 31: aborts the request (a newer navigation). */
	signal?: AbortSignal;
}

export interface LibraryItems {
	library: LibrarySummary;
	items: MediaItem[];
	/** Total matching items across every page (already grouped — a series
	 * counts once, not once per episode) — Runda 10, backs the "1–100 z
	 * 765" counter. */
	total: number;
	page: number;
	page_size: number;
}

/** Thrown by `fetchLibraryItems`/`fetchLibraryRecent`/`fetchLibraryRecommended`/
 * `fetchLibraryPopular` specifically for a 404 — the `/library/[id]` page's
 * own "this library doesn't exist" case, same `MediaNotFoundError`-style
 * split as `fetchMediaDetail`'s below: a real network error is worth a
 * retry button, a deleted/never-existed library id never will be. */
export class LibraryNotFoundError extends Error {}

/** One page of one library's whole browsable grid (Runda 9; paginated,
 * sorted and letter-filterable as of Runda 10) — movies and series (never
 * bare episodes, same `home_candidates`-style grouping the home feed
 * already uses). See `lisek-server::media::library_items`'s doc comment for
 * the response shape and why the library's own name/type rides along
 * instead of a second round trip. */
export async function fetchLibraryItems(
	token: string,
	libraryId: string,
	options: FetchLibraryItemsOptions = {}
): Promise<LibraryItems> {
	const params = new URLSearchParams();
	if (options.page !== undefined) params.set('page', String(options.page));
	if (options.sort !== undefined) params.set('sort', options.sort);
	if (options.letter !== undefined) params.set('letter', options.letter);
	if (options.groupCollections) params.set('group_collections', 'true');
	const query = params.toString();
	const url = `/api/libraries/${encodeURIComponent(libraryId)}/items${query ? `?${query}` : ''}`;

	return timedFetch(
		url,
		{ headers: buildAuthHeader(token), signal: options.signal },
		async (response) => {
			if (response.status === 404) {
				throw new LibraryNotFoundError();
			}
			if (!response.ok) {
				throw new Error(`GET ${url} failed with status ${response.status}`);
			}
			return (await response.json()) as LibraryItems;
		}
	);
}

/** Faza 12: where a letter's first title sits in the unfiltered grid
 * (`index` is 0-based: page `index / page_size + 1`). `#` covers titles
 * starting with anything but A–Z; accented capitals count as their base
 * letter. Only letters with titles are listed, in list order. */
export interface LibraryLetter {
	letter: string;
	index: number;
}

/** The alpha picker's jump table for the same sort and collection
 * grouping the grid shows. */
export async function fetchLibraryLetters(
	token: string,
	libraryId: string,
	options: { sort?: LibrarySort; groupCollections?: boolean; signal?: AbortSignal } = {}
): Promise<LibraryLetter[]> {
	const params = new URLSearchParams();
	if (options.sort !== undefined) params.set('sort', options.sort);
	if (options.groupCollections) params.set('group_collections', 'true');
	const query = params.toString();
	const url = `/api/libraries/${encodeURIComponent(libraryId)}/letters${query ? `?${query}` : ''}`;
	return timedFetch(
		url,
		{ headers: buildAuthHeader(token), signal: options.signal },
		async (response) => {
			if (response.status === 404) throw new LibraryNotFoundError();
			if (!response.ok) throw new Error(`GET ${url} failed with status ${response.status}`);
			return ((await response.json()) as { letters: LibraryLetter[] }).letters;
		}
	);
}

/** One library's "Ostatnio dodane"/"Polecane dla Ciebie"/"Popularne teraz"
 * row (Runda 10) — the shape `fetchLibraryRecent`/`fetchLibraryRecommended`/
 * `fetchLibraryPopular` all return: no pagination fields, since these are
 * small curated rows, not the paginated "all items" grid. */
export interface LibraryRowItems {
	library: LibrarySummary;
	items: MediaItem[];
}

async function fetchLibraryRow(
	token: string,
	libraryId: string,
	segment: 'recent' | 'recommended' | 'popular' | 'collections',
	signal?: AbortSignal
): Promise<LibraryRowItems> {
	const url = `/api/libraries/${encodeURIComponent(libraryId)}/${segment}`;
	return timedFetch(url, { headers: buildAuthHeader(token), signal }, async (response) => {
		if (response.status === 404) {
			throw new LibraryNotFoundError();
		}
		if (!response.ok) {
			throw new Error(`GET ${url} failed with status ${response.status}`);
		}
		return (await response.json()) as LibraryRowItems;
	});
}

/** `/library/[id]`'s "Ostatnio dodane" row — the home feed's own
 * `list_recently_added` logic, scoped to this library (Runda 10). */
export function fetchLibraryRecent(
	token: string,
	libraryId: string,
	signal?: AbortSignal
): Promise<LibraryRowItems> {
	return fetchLibraryRow(token, libraryId, 'recent', signal);
}

/** `/library/[id]`'s "Polecane dla Ciebie" row — the home feed's own
 * `list_recommended` logic, scoped to this library (Runda 10); never mixes
 * in another library's items. */
export function fetchLibraryRecommended(
	token: string,
	libraryId: string,
	signal?: AbortSignal
): Promise<LibraryRowItems> {
	return fetchLibraryRow(token, libraryId, 'recommended', signal);
}

/** `/library/[id]`'s "Popularne teraz" row — the home feed's own
 * `list_popular` logic, scoped to this library (Runda 10). */
export function fetchLibraryPopular(
	token: string,
	libraryId: string,
	signal?: AbortSignal
): Promise<LibraryRowItems> {
	return fetchLibraryRow(token, libraryId, 'popular', signal);
}

/** `/library/[id]`'s "Kolekcje" row (Faza 6): collections with two or
 * more films in this library, as `'collection'` cards. */
export function fetchLibraryCollections(
	token: string,
	libraryId: string,
	signal?: AbortSignal
): Promise<LibraryRowItems> {
	return fetchLibraryRow(token, libraryId, 'collections', signal);
}

/** One collection ("box set") with its films in release order — mirrors
 * `lisek-server::collections::CollectionResponse`. Only the films this
 * account may see are listed (parental controls). */
export interface Collection {
	id: string;
	name: string;
	item_count: number;
	first_year: number | null;
	last_year: number | null;
	poster_url: string;
	backdrop_url: string;
	items: MediaItem[];
}

/** `/collection/[id]`. Throws `MediaNotFoundError` for a 404. */
export async function fetchCollection(token: string, collectionId: string): Promise<Collection> {
	const url = `/api/collections/${encodeURIComponent(collectionId)}`;
	const response = await fetch(url, { headers: buildAuthHeader(token) });
	if (response.status === 404) {
		throw new MediaNotFoundError();
	}
	if (!response.ok) {
		throw new Error(`GET ${url} failed with status ${response.status}`);
	}
	return (await response.json()) as Collection;
}

/** The collection a film belongs to (the detail page's "from the
 * collection" row); `null` when it belongs to none (204). */
export async function fetchItemCollection(
	token: string,
	itemId: string
): Promise<Collection | null> {
	const url = `/api/media/${encodeURIComponent(itemId)}/collection`;
	const response = await fetch(url, { headers: buildAuthHeader(token) });
	if (response.status === 204) return null;
	if (!response.ok) {
		throw new Error(`GET ${url} failed with status ${response.status}`);
	}
	return (await response.json()) as Collection;
}

/** "1977–1983", "2009" or "" — the year span of a collection's films. */
export function yearSpan(first: number | null, last: number | null): string {
	if (first === null) return last === null ? '' : String(last);
	if (last === null || last === first) return String(first);
	return `${first}–${last}`;
}

/** The age badge on a detail page: the certification itself when known
 * ("PG-13"), otherwise "{age}+"; `null` for unrated. */
export function ageLabel(item: Pick<MediaItem, 'age_rating' | 'certification'>): string | null {
	if (item.certification) return item.certification;
	if (item.age_rating !== null && item.age_rating !== undefined) return `${item.age_rating}+`;
	return null;
}

/** Thrown by `fetchMediaDetail` specifically for a 404 — so the Detail View
 * can show "this title doesn't exist" rather than the generic "couldn't
 * load, try again" it shows for every other failure (a real network error
 * is worth retrying; a deleted/never-existed item never will be). */
export class MediaNotFoundError extends Error {}

export async function fetchMediaDetail(token: string, itemId: string): Promise<MediaItem> {
	const response = await fetch(`/api/media/${encodeURIComponent(itemId)}`, {
		headers: buildAuthHeader(token)
	});
	if (response.status === 404) {
		throw new MediaNotFoundError();
	}
	if (!response.ok) {
		throw new Error(`GET /api/media/${itemId} failed with status ${response.status}`);
	}
	return (await response.json()) as MediaItem;
}

/** The "Sezony" section's data for one series `itemId` — an empty array
 * for a movie, or an id the backend doesn't recognize (see
 * `lisek_db::list_series_seasons`'s doc comment on why that's a plain
 * empty result rather than a distinct error here too). Only ever called
 * for an item whose `item_type` is already known to be `'series'` — see
 * the Detail View's own `onMount`/`load`. */
export async function fetchSeriesSeasons(token: string, itemId: string): Promise<SeriesSeason[]> {
	const response = await fetch(`/api/media/${encodeURIComponent(itemId)}/seasons`, {
		headers: buildAuthHeader(token)
	});
	if (!response.ok) {
		throw new Error(`GET /api/media/${itemId}/seasons failed with status ${response.status}`);
	}
	return (await response.json()) as SeriesSeason[];
}

/** Turns one of `MediaItem`'s bare route paths into something an `<img
 * src>` can actually load — see the `poster_url` doc comment above for why
 * the token has to be appended here rather than baked into the feed. Safe
 * to put in a URL query string as-is: session tokens are URL-safe-base64
 * already (see the backend's `token_from_query` doc comment), nothing to
 * percent-encode, but `encodeURIComponent` costs nothing and keeps this
 * correct even if that ever changes. */
export function imageUrl(path: string, _token?: string | null): string {
	// Faza 37: no session token in the address; the browser sends the session cookie (same origin) and the server accepts it for images and media files.
	return path;
}

/**
 * Faza 41: the widths the server makes smaller copies of pictures in
 * (`?w=`, `image_variants` in `/api/client/hello`). Asking for one of them
 * exactly keeps the browser's cache to one entry per size.
 */
export const IMAGE_STEPS = [342, 500, 780, 1280] as const;

/** `path` with `w=<step>` (the smallest step at least `px` wide); unchanged past the largest. */
export function withWidth(path: string, px: number): string {
	const step = IMAGE_STEPS.find((s) => s >= px);
	if (!path || !step) return path;
	return `${path}${path.includes('?') ? '&' : '?'}w=${step}`;
}

/** `path` with `v=<version>` (a "reload" counter after an edit); unchanged for 0. */
export function withVersion(path: string, version: number | string | null | undefined): string {
	if (!path || !version) return path;
	return `${path}${path.includes('?') ? '&' : '?'}v=${version}`;
}

/**
 * `src`, `srcset` and `sizes` for a picture shown `cssWidth` pixels wide:
 * the browser picks the copy for the screen's pixel density (up to 3x). The
 * original is never listed, so a big copy is at most 1280 px wide.
 * `sizes` may be given for fluid layouts (e.g. `"(min-width: 768px) 20vw, 45vw"`).
 */
export function sized(
	path: string,
	cssWidth: number,
	sizes?: string
): { src: string; srcset: string | undefined; sizes: string | undefined } {
	if (!path) return { src: path, srcset: undefined, sizes: undefined };
	const top = IMAGE_STEPS.find((s) => s >= cssWidth * 3) ?? IMAGE_STEPS[IMAGE_STEPS.length - 1];
	const steps = IMAGE_STEPS.filter((s) => s <= top);
	return {
		src: withWidth(path, cssWidth),
		srcset: steps.map((s) => `${withWidth(path, s)} ${s}w`).join(', '),
		sizes: sizes ?? `${cssWidth}px`
	};
}

/** Faza 36: what the library's "Shuffle" plays. */
export type RandomPick = components['schemas']['RandomPick'];

export class NothingToShuffleError extends Error {
	constructor() {
		super('nothing_to_shuffle');
	}
}

/** A random film, or a random series' episode, of a library (unwatched first by default). */
export async function fetchRandomPick(
	token: string,
	libraryId: string,
	preferUnwatched = true
): Promise<RandomPick> {
	const url = `/api/libraries/${encodeURIComponent(libraryId)}/random?prefer_unwatched=${preferUnwatched}`;
	return timedFetch(url, { headers: buildAuthHeader(token) }, async (response) => {
		if (response.status === 404) {
			const code = await response
				.json()
				.then((d: { error_code?: string }) => d.error_code)
				.catch(() => undefined);
			throw code === 'library_not_found' ? new LibraryNotFoundError() : new NothingToShuffleError();
		}
		if (!response.ok) throw new Error(`GET ${url} failed with status ${response.status}`);
		return (await response.json()) as RandomPick;
	});
}
