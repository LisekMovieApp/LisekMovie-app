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
