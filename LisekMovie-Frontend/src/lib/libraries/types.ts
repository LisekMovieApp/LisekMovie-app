/**
 * Faza 28 — the kinds of library Lisek knows, with their icon and labels.
 * `class` says what a library holds: video (films, series, concerts),
 * audio (music, audiobooks), books, or the IPTV list.
 */
export const LIBRARY_TYPES = [
	{ type: 'movies', icon: 'film', class: 'video' },
	{ type: 'tv_shows', icon: 'tv', class: 'video' },
	{ type: 'concerts', icon: 'concert', class: 'video' },
	{ type: 'music', icon: 'music', class: 'audio' },
	{ type: 'audiobooks', icon: 'headphones', class: 'audio' },
	{ type: 'ebooks', icon: 'book', class: 'book' },
	{ type: 'live_tv', icon: 'tv', class: 'iptv' }
] as const;

export type LibraryKind = (typeof LIBRARY_TYPES)[number]['type'];
export type LibraryClass = (typeof LIBRARY_TYPES)[number]['class'];

export function libraryClass(type: string): LibraryClass {
	return LIBRARY_TYPES.find((t) => t.type === type)?.class ?? 'video';
}

/** A subtitle as the server stores it: trimmed, spaces collapsed, empty = none. */
export function cleanSubtitle(value: string): string | null {
	const text = value.split(/\s+/).filter(Boolean).join(' ');
	return text === '' ? null : text;
}

export const MAX_SUBTITLE = 80;

/** Why a subtitle cannot be saved (a message key), or null. */
export function subtitleProblem(value: string): string | null {
	const text = cleanSubtitle(value);
	return text !== null && [...text].length > MAX_SUBTITLE ? 'admin.subtitle_too_long' : null;
}

/**
 * Faza 29: a library's name with its subtitle for plain text (options,
 * tooltips, screen readers): "Seriale · Anime". Two libraries with the
 * same name are told apart by it.
 */
export function libraryLabel(library: { name: string; subtitle?: string | null }, separator = ' · '): string {
	const subtitle = (library.subtitle ?? '').trim();
	return subtitle ? `${library.name}${separator}${subtitle}` : library.name;
}
