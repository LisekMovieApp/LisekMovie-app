/**
 * Faza 28 — e-book libraries: books (one per title, several formats),
 * the reader's files, the account's reading position and annotations.
 */
import { timedFetch } from '$lib/net/timeout';
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';
import { assertOk } from '$lib/admin/api';
import { imageUrl } from '$lib/media/api';

type Schemas = components['schemas'];
export type Ebook = Schemas['EbookRow'];
export type EbookDetail = Schemas['EbookDetail'];
export type ReaderFile = Schemas['ReaderFile'];
export type Annotation = Schemas['EbookAnnotation'];
export type EbookProgress = Schemas['EbookProgress'];
export type EbookEdit = Schemas['EbookEdit'];
export type ComicInfo = Schemas['ComicInfo'];

export const EBOOK_FILTERS = ['all', 'in_progress', 'unread', 'finished'] as const;
export type EbookFilter = (typeof EBOOK_FILTERS)[number];
export const EBOOK_SORTS = ['title', 'author', 'series', 'recent', 'read'] as const;
export type EbookSort = (typeof EBOOK_SORTS)[number];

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

export function fetchEbooks(token: string, libraryId: string, filter: EbookFilter, sort: EbookSort, q = ''): Promise<Ebook[]> {
	const params = new URLSearchParams({ sort });
	if (filter !== 'all') params.set('filter', filter);
	if (q.trim()) params.set('q', q.trim());
	return request(token, `/api/ebooks/${encodeURIComponent(libraryId)}/books?${params}`);
}

export const fetchEbook = (token: string, id: string) => request<EbookDetail>(token, `/api/ebooks/books/${encodeURIComponent(id)}`);
export const fetchContinueReading = (token: string) => request<Ebook[]>(token, '/api/ebooks/continue');
export const fetchComic = (token: string, fileId: string) => request<ComicInfo>(token, `/api/ebooks/files/${encodeURIComponent(fileId)}/pages`);

export function saveReading(token: string, bookId: string, body: { file_id: string | null; locator: string; fraction: number; finished?: boolean }, keepalive = false) {
	return request<void>(token, `/api/ebooks/books/${encodeURIComponent(bookId)}/progress`, {
		method: 'PUT',
		keepalive,
		body: JSON.stringify({ ...body, fraction: Math.max(0, Math.min(1, body.fraction)) })
	});
}

export const addAnnotation = (token: string, bookId: string, a: { kind: 'bookmark' | 'highlight' | 'note'; locator: string; quote?: string | null; note?: string | null; color?: string | null }) =>
	request<Annotation>(token, `/api/ebooks/books/${encodeURIComponent(bookId)}/annotations`, { method: 'POST', body: JSON.stringify(a) });
export const updateAnnotation = (token: string, id: string, note: string | null, color?: string | null) =>
	request<void>(token, `/api/ebooks/annotations/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify({ note, color }) });
export const deleteAnnotation = (token: string, id: string) =>
	request<void>(token, `/api/ebooks/annotations/${encodeURIComponent(id)}`, { method: 'DELETE' });
export const editEbook = (token: string, id: string, edit: EbookEdit) =>
	request<EbookEdit>(token, `/api/admin/ebooks/books/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify(edit) });

export const ebookCover = (id: string, token: string) => imageUrl(`/api/ebooks/books/${id}/cover`, token);
export const fileUrl = (fileId: string, kind: 'content' | 'download' | 'epub', token: string) => imageUrl(`/api/ebooks/files/${fileId}/${kind}`, token);
export const pageUrl = (fileId: string, page: number, token: string) => imageUrl(`/api/ebooks/files/${fileId}/page/${page}`, token);

/** Bytes as "1,2 MB". */
export function size(bytes: number | null | undefined): string {
	if (!bytes) return '';
	const units = ['B', 'KB', 'MB', 'GB'];
	let v = bytes;
	let i = 0;
	while (v >= 1024 && i < units.length - 1) {
		v /= 1024;
		i++;
	}
	return `${v.toLocaleString('pl-PL', { maximumFractionDigits: i === 0 ? 0 : 1 })} ${units[i]}`;
}

/** Reader settings kept in this browser. */
export interface ReaderSettings {
	theme: 'light' | 'dark' | 'sepia';
	fontSize: number;
	lineHeight: number;
	font: 'serif' | 'sans';
	flow: 'paginated' | 'scrolled';
	fit: 'width' | 'height';
	rtl: boolean | null;
}

export const DEFAULT_SETTINGS: ReaderSettings = { theme: 'dark', fontSize: 100, lineHeight: 1.5, font: 'serif', flow: 'paginated', fit: 'height', rtl: null };

const SETTINGS_KEY = 'lisek.reader.v1';

export function loadSettings(): ReaderSettings {
	try {
		const raw = JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? 'null') as Partial<ReaderSettings> | null;
		return { ...DEFAULT_SETTINGS, ...(raw ?? {}) };
	} catch {
		return { ...DEFAULT_SETTINGS };
	}
}

export function storeSettings(settings: ReaderSettings) {
	try {
		localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
	} catch {
		/* not remembered */
	}
}

export const THEMES: Record<ReaderSettings['theme'], { background: string; color: string }> = {
	light: { background: '#ffffff', color: '#1a1a1a' },
	dark: { background: '#121212', color: '#e6e6e6' },
	sepia: { background: '#f4ecd8', color: '#5b4636' }
};

/** The page to show next in a comic, honouring right-to-left reading. */
export function comicStep(page: number, pages: number, direction: 'left' | 'right', rtl: boolean): number {
	const forward = (direction === 'right') !== rtl;
	return Math.max(0, Math.min(pages - 1, page + (forward ? 1 : -1)));
}

/** Text-search matches in a plain text: start offsets, at most `limit`. */
export function findAll(text: string, query: string, limit = 200): number[] {
	const q = query.trim().toLocaleLowerCase('pl');
	if (q.length < 2) return [];
	const hay = text.toLocaleLowerCase('pl');
	const out: number[] = [];
	for (let i = hay.indexOf(q); i >= 0 && out.length < limit; i = hay.indexOf(q, i + q.length)) out.push(i);
	return out;
}
