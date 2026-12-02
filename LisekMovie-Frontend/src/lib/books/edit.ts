/**
 * Faza 33 — editing audiobooks and e-books (administrator): fields that
 * later scans keep, "Przywróć z pliku", covers, an audiobook's chapters
 * and an e-book's formats. The rules are the server's (`book_edit.rs`);
 * this module only talks to it and checks the form before sending.
 */
import { buildAuthHeader } from '$lib/auth';
import { assertOk } from '$lib/admin/api';

export type BookKind = 'audiobooks' | 'ebooks';

/** Every field of the form, by kind (the server's EDITABLE). */
export const FIELDS: Record<BookKind, readonly string[]> = {
	audiobooks: ['title', 'author', 'narrator', 'series', 'series_index', 'year', 'description', 'genre', 'language', 'publisher', 'isbn'],
	ebooks: ['title', 'author', 'series', 'series_index', 'year', 'description', 'language', 'publisher', 'isbn', 'genre']
};

/** Numbers among the fields. */
const NUMERIC = new Set(['series_index', 'year']);

export type BookForm = Record<string, string | number | null>;

export interface EditResult {
	values: BookForm;
	locked_fields: string[];
}

/** The form's starting values from a book row. */
export function formOf(kind: BookKind, book: Record<string, unknown>): BookForm {
	const form: BookForm = {};
	for (const field of FIELDS[kind]) {
		const value = book[field];
		form[field] = typeof value === 'number' || typeof value === 'string' ? value : null;
	}
	return form;
}

/** Empty text is "no value"; numbers stay numbers. */
export function normalize(kind: BookKind, form: BookForm): BookForm {
	const out: BookForm = {};
	for (const field of FIELDS[kind]) {
		const value = form[field];
		if (NUMERIC.has(field)) {
			const n = typeof value === 'number' ? value : value === null || String(value).trim() === '' ? null : Number(String(value).replace(',', '.'));
			out[field] = n === null || Number.isNaN(n) ? null : n;
		} else {
			const text = value === null || value === undefined ? '' : String(value).trim();
			out[field] = text === '' ? null : text;
		}
	}
	if (out.title === null) out.title = '';
	return out;
}

/** Fields whose value differs from the starting one. */
export function changedFields(kind: BookKind, form: BookForm, original: BookForm): string[] {
	const a = normalize(kind, form);
	const b = normalize(kind, original);
	return FIELDS[kind].filter((f) => a[f] !== b[f]);
}

/** A message key for the first problem in the form, or null. */
export function validate(kind: BookKind, form: BookForm): string | null {
	const v = normalize(kind, form);
	if (!v.title) return 'book_edit.errors.title_required';
	if (String(v.title).length > 300) return 'book_edit.errors.too_long';
	const year = v.year as number | null;
	if (year !== null && (!Number.isInteger(year) || year < 1000 || year > 2200)) return 'book_edit.errors.year';
	const index = v.series_index as number | null;
	if (index !== null && (index < 0 || index > 100000)) return 'book_edit.errors.series_index';
	if (v.isbn !== null && !/^[0-9A-Za-z\- ]{1,40}$/.test(String(v.isbn))) return 'book_edit.errors.isbn';
	if (v.language !== null && String(v.language).length > 35) return 'book_edit.errors.language';
	for (const f of ['author', 'narrator', 'series', 'publisher']) if (v[f] !== null && v[f] !== undefined && String(v[f]).length > 300) return 'book_edit.errors.too_long';
	if (v.genre !== null && String(v.genre).length > 100) return 'book_edit.errors.too_long';
	if (v.description !== null && String(v.description).length > 20000) return 'book_edit.errors.too_long';
	return null;
}

async function call<T>(token: string, path: string, init: RequestInit = {}): Promise<T> {
	const response = await fetch(path, { ...init, headers: { ...buildAuthHeader(token), ...(init.headers ?? {}) } });
	await assertOk(response);
	if (response.status === 204) return undefined as T;
	return (await response.json()) as T;
}

const json = (body: unknown): RequestInit => ({ body: JSON.stringify(body), headers: { 'Content-Type': 'application/json' } });
const enc = encodeURIComponent;

export async function saveBook(kind: BookKind, token: string, id: string, form: BookForm, restore: string[] = []): Promise<EditResult> {
	const values = normalize(kind, form);
	const answer = await call<Record<string, unknown>>(token, `/api/admin/${kind}/books/${enc(id)}`, { method: 'PUT', ...json({ ...values, restore }) });
	const { locked_fields, ...rest } = answer as { locked_fields: string[] } & Record<string, unknown>;
	return { values: formOf(kind, rest), locked_fields };
}

export interface CoverAnswer {
	url: string;
	custom: boolean;
}

/** Largest picture sent (the server checks again). */
export const MAX_COVER_BYTES = 10 * 1024 * 1024;
export const COVER_TYPES = ['image/png', 'image/jpeg', 'image/webp'];

/** A message key when the picture cannot be sent, or null. */
export function coverFileProblem(file: { type: string; size: number }): string | null {
	if (!COVER_TYPES.includes(file.type)) return 'book_edit.errors.cover_type';
	if (file.size > MAX_COVER_BYTES) return 'book_edit.errors.cover_size';
	return null;
}

export const uploadCover = (kind: BookKind, token: string, id: string, file: Blob) =>
	call<CoverAnswer>(token, `/api/admin/${kind}/books/${enc(id)}/cover`, { method: 'PUT', body: file, headers: { 'Content-Type': file.type || 'application/octet-stream' } });
export const coverFromLink = (kind: BookKind, token: string, id: string, url: string) =>
	call<CoverAnswer>(token, `/api/admin/${kind}/books/${enc(id)}/cover`, { method: 'PUT', ...json({ url: url.trim() }) });
export const resetCover = (kind: BookKind, token: string, id: string) => call<CoverAnswer>(token, `/api/admin/${kind}/books/${enc(id)}/cover`, { method: 'DELETE' });

export interface CoverCandidate {
	key: string;
	source: 'folder' | 'embedded';
	label: string;
}

export const coverCandidates = (kind: BookKind, token: string, id: string) => call<CoverCandidate[]>(token, `/api/admin/${kind}/books/${enc(id)}/cover/candidates`);
export const pickCover = (kind: BookKind, token: string, id: string, key: string) =>
	call<CoverAnswer>(token, `/api/admin/${kind}/books/${enc(id)}/cover/pick`, { method: 'POST', ...json({ key }) });

/** A candidate's picture as an object URL (the admin route needs the header). */
export async function candidatePicture(kind: BookKind, token: string, id: string, key: string): Promise<string> {
	const response = await fetch(`/api/admin/${kind}/books/${enc(id)}/cover/candidate?key=${enc(key)}`, { headers: buildAuthHeader(token) });
	await assertOk(response);
	return URL.createObjectURL(await response.blob());
}

export interface ChapterInput {
	title: string;
	start_seconds: number;
}

export const saveChapters = (token: string, id: string, chapters: ChapterInput[]) =>
	call<void>(token, `/api/admin/audiobooks/books/${enc(id)}/chapters`, { method: 'PUT', ...json(chapters) });
export const restoreChapters = (token: string, id: string) => call<void>(token, `/api/admin/audiobooks/books/${enc(id)}/chapters`, { method: 'DELETE' });

export const setDefaultFile = (token: string, id: string, fileId: string | null) =>
	call<void>(token, `/api/admin/ebooks/books/${enc(id)}/default-file`, { method: 'PUT', ...json({ file_id: fileId }) });
export const mergeBooks = (token: string, id: string, others: string[]) =>
	call<{ moved_files: number }>(token, `/api/admin/ebooks/books/${enc(id)}/merge`, { method: 'POST', ...json({ book_ids: others }) });
export const splitFile = (token: string, fileId: string) => call<{ book_id: string }>(token, `/api/admin/ebooks/files/${enc(fileId)}/split`, { method: 'POST', ...json({}) });

/** "1:02:03" / "62:03" / "45" / "45,5" → seconds; null when unreadable. */
export function parseClock(text: string): number | null {
	const parts = text.trim().replace(',', '.').split(':');
	if (parts.length === 0 || parts.length > 3 || parts.some((p) => p === '' || !/^\d+(\.\d+)?$/.test(p))) return null;
	return parts.reduce((total, part) => total * 60 + Number(part), 0);
}

/** Seconds → "h:mm:ss" (or "m:ss"). */
export function formatClock(seconds: number): string {
	const s = Math.max(0, Math.round(seconds));
	const h = Math.floor(s / 3600);
	const m = Math.floor((s % 3600) / 60);
	const r = String(s % 60).padStart(2, '0');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${r}` : `${m}:${r}`;
}

export interface ChapterRow {
	title: string;
	start: string;
}

/** The chapter rows checked and sorted, or a message key. */
export function chaptersFrom(rows: ChapterRow[], duration: number): ChapterInput[] | string {
	if (rows.length === 0) return 'book_edit.errors.chapters_empty';
	const out: ChapterInput[] = [];
	for (const row of rows) {
		const title = row.title.trim();
		if (!title || title.length > 300) return 'book_edit.errors.chapter_title';
		const start = parseClock(row.start);
		if (start === null || (duration > 0 && start >= duration)) return 'book_edit.errors.chapter_start';
		out.push({ title, start_seconds: start });
	}
	out.sort((a, b) => a.start_seconds - b.start_seconds);
	for (let i = 1; i < out.length; i++) if (out[i].start_seconds - out[i - 1].start_seconds < 1) return 'book_edit.errors.chapters_close';
	out[0].start_seconds = 0;
	return out;
}
