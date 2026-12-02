/**
 * Faza 28 — concerts: video files with an artist, tour, venue and date,
 * shown as 16:9 cards with an artist filter and a set list.
 */
import { timedFetch } from '$lib/net/timeout';
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';
import { assertOk } from '$lib/admin/api';

type Schemas = components['schemas'];
export type ConcertCard = Schemas['ConcertCard'];
export type ConcertDetail = Schemas['ConcertDetail'];
export type ConcertInfo = Schemas['ConcertInfo'];
export type ConcertList = Schemas['ConcertList'];

export const CONCERT_SORTS = ['date_desc', 'date_asc', 'artist', 'title', 'recent'] as const;
export type ConcertSort = (typeof CONCERT_SORTS)[number];

async function get<T>(token: string, path: string): Promise<T> {
	return timedFetch(path, { headers: buildAuthHeader(token), cache: 'no-store' }, async (response) => {
		await assertOk(response);
		return (await response.json()) as T;
	});
}

export function fetchConcerts(token: string, libraryId: string, artist: string | null, sort: ConcertSort): Promise<ConcertList> {
	const query = new URLSearchParams({ sort });
	if (artist) query.set('artist', artist);
	return get(token, `/api/concerts/${encodeURIComponent(libraryId)}?${query}`);
}

export const fetchConcert = (token: string, itemId: string) =>
	get<ConcertDetail>(token, `/api/concerts/items/${encodeURIComponent(itemId)}`);

export async function saveConcert(token: string, itemId: string, info: ConcertInfo): Promise<ConcertInfo> {
	const response = await fetch(`/api/admin/concerts/items/${encodeURIComponent(itemId)}`, {
		method: 'PUT',
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify(info)
	});
	await assertOk(response);
	return (await response.json()) as ConcertInfo;
}

/** "14 lipca 2019" for a full date, the year alone otherwise. */
export function concertDate(info: Pick<ConcertInfo, 'date' | 'year'>, locale: string): string {
	if (info.date) {
		const d = new Date(`${info.date}T12:00:00Z`);
		if (!Number.isNaN(d.getTime()))
			return new Intl.DateTimeFormat(locale, { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' }).format(d);
	}
	return info.year ? String(info.year) : '';
}

/** `1:02:03` / `4:05` for a set-list start. */
export function clock(seconds: number): string {
	const total = Math.max(0, Math.floor(seconds));
	const h = Math.floor(total / 3600);
	const m = Math.floor((total % 3600) / 60);
	const s = total % 60;
	const two = (n: number) => String(n).padStart(2, '0');
	return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}
