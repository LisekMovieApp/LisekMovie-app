/**
 * Faza 28 — audiobook libraries: books, their files and chapters, the
 * account's position (synced through the server) and bookmarks.
 */
import { timedFetch } from '$lib/net/timeout';
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';
import { assertOk } from '$lib/admin/api';
import { imageUrl } from '$lib/media/api';

type Schemas = components['schemas'];
export type Book = Schemas['AudiobookRow'];
export type BookDetail = Schemas['BookDetail'];
export type Chapter = Schemas['ChapterRow'];
export type Bookmark = Schemas['BookmarkRow'];
export type BookFile = Schemas['PlayerFile'];
export type BookEdit = Schemas['AudiobookEdit'];

export const BOOK_FILTERS = ['all', 'in_progress', 'unheard', 'finished'] as const;
export type BookFilter = (typeof BOOK_FILTERS)[number];
export const BOOK_SORTS = ['title', 'author', 'series', 'recent', 'listened'] as const;
export type BookSort = (typeof BOOK_SORTS)[number];

async function request<T>(token: string, path: string, init: RequestInit = {}): Promise<T> {
	return timedFetch(
		path,
		{ ...init, cache: 'no-store', headers: { ...buildAuthHeader(token), ...(init.body ? { 'Content-Type': 'application/json' } : {}) } },
		async (response) => {
			await assertOk(response);
			if (response.status === 204) return undefined as T;
			return (await response.json()) as T;
		}
	);
}

export function fetchBooks(token: string, libraryId: string, filter: BookFilter, sort: BookSort, q = ''): Promise<Book[]> {
	const params = new URLSearchParams({ sort });
	if (filter !== 'all') params.set('filter', filter);
	if (q.trim()) params.set('q', q.trim());
	return request(token, `/api/audiobooks/${encodeURIComponent(libraryId)}/books?${params}`);
}

export const fetchBook = (token: string, id: string) => request<BookDetail>(token, `/api/audiobooks/books/${encodeURIComponent(id)}`);
export const fetchContinueListening = (token: string) => request<Book[]>(token, '/api/audiobooks/continue');

export function saveProgress(token: string, bookId: string, position: number, extra: { finished?: boolean; speed?: number } = {}, keepalive = false) {
	return request<void>(token, `/api/audiobooks/books/${encodeURIComponent(bookId)}/progress`, {
		method: 'PUT',
		keepalive,
		body: JSON.stringify({ position_seconds: Math.max(0, position), ...extra })
	});
}

export const addBookmark = (token: string, bookId: string, position: number, note: string | null) =>
	request<Bookmark>(token, `/api/audiobooks/books/${encodeURIComponent(bookId)}/bookmarks`, {
		method: 'POST',
		body: JSON.stringify({ position_seconds: position, note })
	});
export const updateBookmark = (token: string, id: string, note: string | null) =>
	request<void>(token, `/api/audiobooks/bookmarks/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify({ note }) });
export const deleteBookmark = (token: string, id: string) =>
	request<void>(token, `/api/audiobooks/bookmarks/${encodeURIComponent(id)}`, { method: 'DELETE' });
export const editBook = (token: string, id: string, edit: BookEdit) =>
	request<BookEdit>(token, `/api/admin/audiobooks/books/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify(edit) });

export const bookCover = (id: string, token: string) => imageUrl(`/api/audiobooks/books/${id}/cover`, token);
export function fileStream(fileId: string, token: string, start = 0): string {
	return imageUrl(`/api/audiobooks/files/${fileId}/stream${start > 0 ? `?start=${start.toFixed(1)}` : ''}`, token);
}

/** The chapter playing at `seconds` (book time); -1 before the first. */
export function chapterAt(chapters: Chapter[], seconds: number): number {
	let found = -1;
	for (let i = 0; i < chapters.length; i++) {
		if (chapters[i].start_seconds <= seconds + 0.25) found = i;
		else break;
	}
	return found;
}

/** The file holding book time `seconds` and the time inside it. */
export function locate(files: { offset_seconds: number; duration_seconds: number }[], seconds: number): { index: number; inner: number } {
	if (files.length === 0) return { index: -1, inner: 0 };
	let index = 0;
	for (let i = 0; i < files.length; i++) if (files[i].offset_seconds <= seconds) index = i;
	const inner = Math.max(0, seconds - files[index].offset_seconds);
	return { index, inner: Math.min(inner, Math.max(0, files[index].duration_seconds)) };
}

export const SPEEDS = [0.5, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3] as const;

/** Grouping of a list by author or series; books without one go last. */
export function groupBy<T extends { author?: string | null; series?: string | null; series_index?: number | null }>(books: T[], key: 'author' | 'series'): { name: string | null; books: T[] }[] {
	const map = new Map<string, T[]>();
	for (const b of books) {
		const name = (b[key] ?? '').trim();
		map.set(name, [...(map.get(name) ?? []), b]);
	}
	const groups = [...map.entries()].map(([name, list]) => ({
		name: name || null,
		books: key === 'series' ? [...list].sort((a, b) => (a.series_index ?? 1e9) - (b.series_index ?? 1e9)) : list
	}));
	return groups.sort((a, b) => (a.name === null ? 1 : b.name === null ? -1 : a.name.localeCompare(b.name, 'pl')));
}
