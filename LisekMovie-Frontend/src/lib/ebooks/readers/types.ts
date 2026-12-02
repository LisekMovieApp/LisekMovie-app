/**
 * Faza 28 — what the reader page asks of every reader (EPUB, PDF, comic,
 * HTML/text): where it is, how to move, the table of contents, search.
 */
import type { ReaderSettings } from '../api';

export interface Location {
	/** Reader specific: an EPUB CFI, `page:12`, `pos:0.4321`. */
	locator: string;
	/** 0..1 through the book. */
	fraction: number;
	/** Shown to the user: "Strona 12 z 300", "34%". */
	label: string;
}

export interface TocEntry {
	label: string;
	locator: string;
	depth: number;
}

export interface SearchHit {
	locator: string;
	excerpt: string;
}

export interface ReaderApi {
	next(): void;
	prev(): void;
	goTo(locator: string): void;
	search(query: string): Promise<SearchHit[]>;
}

export interface ReaderProps {
	/** URL of the content (token included). */
	url: string;
	token: string;
	settings: ReaderSettings;
	start: string | null;
	onlocation: (location: Location) => void;
	ontoc: (toc: TocEntry[]) => void;
	onerror: (code: string) => void;
	/** EPUB: the user selected text (for a highlight). */
	onselect?: (selection: { locator: string; quote: string } | null) => void;
	highlights?: { id: string; locator: string; color: string | null }[];
}

/** A short piece of text around a match. */
export function excerpt(text: string, at: number, length: number): string {
	const start = Math.max(0, at - 40);
	const end = Math.min(text.length, at + length + 60);
	return `${start > 0 ? '…' : ''}${text.slice(start, end).replace(/\s+/g, ' ').trim()}${end < text.length ? '…' : ''}`;
}

/**
 * Faza 31 — every reader gets its file through `fetch` (an ArrayBuffer or
 * text) and renders it inside the app. Nothing navigates to a file URL or
 * hands it to the browser's own viewer, which in Firefox ends in a
 * download (no PDF viewer in a sandboxed document, no EPUB viewer at all).
 * The error is a reader error code (`ebooks.errors.*`).
 */
export class BookLoadError extends Error {
	constructor(readonly code: string) {
		super(code);
	}
}

export function bookErrorCode(status: number): string {
	if (status === 501) return 'converter_missing';
	if (status === 415) return 'not_readable';
	if (status === 413) return 'file_too_large';
	if (status === 422) return 'bad_book';
	return 'load_failed';
}

export async function fetchBook(url: string, headers: Record<string, string>, as: 'buffer'): Promise<ArrayBuffer>;
export async function fetchBook(url: string, headers: Record<string, string>, as: 'text'): Promise<string>;
export async function fetchBook(url: string, headers: Record<string, string>, as: 'buffer' | 'text'): Promise<ArrayBuffer | string> {
	let response: Response;
	try {
		response = await fetch(url, { headers, credentials: 'same-origin' });
	} catch {
		throw new BookLoadError('load_failed');
	}
	if (!response.ok) throw new BookLoadError(bookErrorCode(response.status));
	return as === 'buffer' ? response.arrayBuffer() : response.text();
}
