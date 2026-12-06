/**
 * Faza 35 — one colour and icon per kind of content, the same on every
 * chart, legend and filter. Gold (the accent of the app) is video.
 */
import type { IconName } from '$lib/components/Icon.svelte';

export const FAMILIES = ['video', 'music', 'audiobook', 'ebook', 'tv'] as const;
export type Family = (typeof FAMILIES)[number];

export const FAMILY_COLORS: Record<Family, string> = {
	video: '#bda24d',
	music: '#4fb3a9',
	audiobook: '#b07cd8',
	ebook: '#5b9be0',
	tv: '#e0715b'
};

export const KINDS = [
	'movie',
	'episode',
	'concert',
	'music',
	'audiobook',
	'ebook',
	'tv',
	'iptv'
] as const;

export function familyOf(kind: string): Family {
	if (kind === 'movie' || kind === 'episode' || kind === 'concert') return 'video';
	if (kind === 'tv' || kind === 'iptv') return 'tv';
	if (kind === 'music' || kind === 'audiobook' || kind === 'ebook') return kind;
	return 'video';
}

/** Shades within a family, so films / series / concerts differ a little. */
const KIND_COLORS: Record<string, string> = {
	movie: '#bda24d',
	episode: '#d9c27a',
	concert: '#8a7638',
	music: '#4fb3a9',
	audiobook: '#b07cd8',
	ebook: '#5b9be0',
	tv: '#e0715b',
	iptv: '#f0a08f'
};

export function kindColor(kind: string): string {
	return KIND_COLORS[kind] ?? '#8a8a8a';
}

export const KIND_ICONS: Record<string, IconName> = {
	movie: 'film',
	episode: 'tv',
	concert: 'concert',
	music: 'music',
	audiobook: 'headphones',
	ebook: 'book',
	tv: 'tv',
	iptv: 'globe'
};

/** Library type → (icon, colour). */
export function libraryLook(type: string): { icon: IconName; color: string } {
	switch (type) {
		case 'movies':
			return { icon: 'film', color: KIND_COLORS.movie };
		case 'tv_shows':
			return { icon: 'tv', color: KIND_COLORS.episode };
		case 'concerts':
			return { icon: 'concert', color: KIND_COLORS.concert };
		case 'music':
			return { icon: 'music', color: KIND_COLORS.music };
		case 'audiobooks':
			return { icon: 'headphones', color: KIND_COLORS.audiobook };
		case 'ebooks':
			return { icon: 'book', color: KIND_COLORS.ebook };
		case 'live_tv':
			return { icon: 'globe', color: KIND_COLORS.iptv };
		default:
			return { icon: 'stack', color: '#8a8a8a' };
	}
}

/** A colour for the n-th series of a chart without a fixed palette. */
export const PALETTE = [
	'#bda24d',
	'#4fb3a9',
	'#e0715b',
	'#5b9be0',
	'#b07cd8',
	'#9fc46a',
	'#e0b45b',
	'#7d8a99'
];
export function paletteColor(index: number): string {
	return PALETTE[index % PALETTE.length];
}

export const METHOD_COLORS: Record<string, string> = {
	direct_play: '#6fbf73',
	remux: '#5b9be0',
	transcode: '#e0715b'
};
