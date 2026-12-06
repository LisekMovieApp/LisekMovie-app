// Faza 34: brand data for the metadata providers — logo file, display name,
// home page and how the logo sits on its tile. Kept apart from
// `$lib/admin/providers.ts` (the API calls) so the About page, which any
// signed-in user can open, does not pull in admin request code.
//
// Logos live in `$lib/assets/providers/` (copied from the owners' brand
// pages, sanitised, see docs/PROVIDER_LOGOS.md). They are imported through
// Vite with `?no-inline`, so every logo is emitted as its own hashed file
// under `/_app/immutable/` (long-lived cache, correct Content-Type) instead
// of being inlined as a data URI. The logos are never recoloured: contrast
// comes from the tile background chosen per logo.

const LOGO_FILES = import.meta.glob<string>('./assets/providers/*.{svg,png}', {
	eager: true,
	import: 'default',
	query: '?no-inline'
});

/** Logo file name (`tmdb.svg`) → built URL. */
export const LOGO_URLS: Record<string, string> = Object.fromEntries(
	Object.entries(LOGO_FILES).map(([path, url]) => [path.slice(path.lastIndexOf('/') + 1), url])
);

/**
 * Tile background behind a logo:
 * - `dark` — the shared dark tile (logos with white or light parts),
 * - `light` — a light tile (logos with dark-grey parts, VGMdb),
 * - `card` — the logo brings its own full-bleed card background.
 */
export type LogoTone = 'dark' | 'light' | 'card';

export type ProviderGroup = 'video' | 'anime' | 'music_videos' | 'music' | 'games';

/** Display order of the groups on the plugins page. */
export const PROVIDER_GROUPS: ProviderGroup[] = [
	'video',
	'anime',
	'music_videos',
	'music',
	'games'
];

export interface ProviderBrand {
	/** Canonical key, the same as the backend's `provider_key`. */
	key: string;
	name: string;
	/** Public home page (not the API-key page — the backend sends that). */
	homepage: string;
	/** File in `$lib/assets/providers/`; absent → initials fallback. */
	logo?: string;
	tone: LogoTone;
	/**
	 * Padding inside the tile in % of its width — evens out the optical
	 * size of tall vs. wide logos (a wide wordmark gets less padding).
	 */
	inset: number;
}

export const PROVIDER_BRANDS: Record<string, ProviderBrand> = {
	tmdb: {
		key: 'tmdb',
		name: 'TMDB',
		homepage: 'https://www.themoviedb.org',
		logo: 'tmdb.svg',
		tone: 'dark',
		inset: 7
	},
	tvdb: {
		key: 'tvdb',
		name: 'TheTVDB',
		homepage: 'https://thetvdb.com',
		logo: 'thetvdb.png',
		tone: 'dark',
		inset: 14
	},
	imdb: {
		key: 'imdb',
		name: 'IMDb',
		homepage: 'https://www.imdb.com',
		logo: 'imdb.svg',
		tone: 'dark',
		inset: 12
	},
	omdb: {
		key: 'omdb',
		name: 'OMDb',
		homepage: 'https://www.omdbapi.com',
		tone: 'dark',
		inset: 12
	},
	anilist: {
		key: 'anilist',
		name: 'AniList',
		homepage: 'https://anilist.co',
		logo: 'anilist.svg',
		tone: 'card',
		inset: 0
	},
	anidb: {
		key: 'anidb',
		name: 'aniDB',
		homepage: 'https://anidb.net',
		logo: 'anidb.svg',
		tone: 'card',
		inset: 0
	},
	anisearch: {
		key: 'anisearch',
		name: 'aniSearch',
		homepage: 'https://www.anisearch.com',
		logo: 'anisearch.svg',
		tone: 'card',
		inset: 0
	},
	imvdb: {
		key: 'imvdb',
		name: 'IMVDb',
		homepage: 'https://imvdb.com',
		logo: 'imvdb.png',
		tone: 'dark',
		inset: 10
	},
	vgmdb: {
		key: 'vgmdb',
		name: 'VGMdb',
		homepage: 'https://vgmdb.net',
		logo: 'vgmdb.png',
		tone: 'light',
		inset: 8
	},
	audiodb: {
		key: 'audiodb',
		name: 'TheAudioDB',
		homepage: 'https://www.theaudiodb.com',
		logo: 'theaudiodb.svg',
		tone: 'dark',
		inset: 8
	}
};

/** Other spellings seen in the wild → canonical key (after `squash`). */
const ALIASES: Record<string, string> = {
	thetvdb: 'tvdb',
	tvdbv4: 'tvdb',
	themoviedb: 'tmdb',
	themoviedatabase: 'tmdb',
	theaudiodb: 'audiodb',
	internetmoviedatabase: 'imdb',
	openmoviedatabase: 'omdb',
	internetmusicvideodatabase: 'imvdb'
};

function squash(value: string): string {
	return value.toLowerCase().replace(/[^a-z0-9]/g, '');
}

/** `TheTVDB`, `thetvdb`, `tvdb`, ` The-TVDB ` → `tvdb`; unknown → squashed input. */
export function normalizeProviderKey(value: string): string {
	const squashed = squash(value);
	return ALIASES[squashed] ?? squashed;
}

/** Brand data for a key or display name, or null for an unknown provider. */
export function providerBrand(value: string | null | undefined): ProviderBrand | null {
	if (!value) return null;
	return PROVIDER_BRANDS[normalizeProviderKey(value)] ?? null;
}

/** Built URL of a provider's logo, or null when it has none (fallback tile). */
export function providerLogoUrl(value: string | null | undefined): string | null {
	const file = providerBrand(value)?.logo;
	return file ? (LOGO_URLS[file] ?? null) : null;
}

/** Up to two letters for the fallback tile: `OMDb` → `OM`, `My Source` → `MS`. */
export function providerInitials(name: string): string {
	const words = name
		.trim()
		.split(/[\s_-]+/)
		.filter(Boolean);
	if (words.length === 0) return '?';
	if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
	return (words[0][0] + words[1][0]).toUpperCase();
}

/**
 * The plugins-page group for a provider, from what it covers. A provider
 * covering films or series goes to `video` even when it also covers
 * anime (TMDB, TheTVDB); the rest go by their first coverage.
 */
export function providerGroup(covers: readonly string[]): ProviderGroup {
	if (covers.includes('movies') || covers.includes('series')) return 'video';
	if (covers.includes('anime')) return 'anime';
	if (covers.includes('music_videos')) return 'music_videos';
	if (covers.includes('music')) return 'music';
	if (covers.includes('games')) return 'games';
	return 'video';
}

/** Items grouped by `providerGroup`, in `PROVIDER_GROUPS` order, empty groups dropped. */
export function groupProviders<T extends { covers: readonly string[] }>(
	items: readonly T[]
): { group: ProviderGroup; items: T[] }[] {
	return PROVIDER_GROUPS.map((group) => ({
		group,
		items: items.filter((item) => providerGroup(item.covers) === group)
	})).filter((entry) => entry.items.length > 0);
}

// Attribution wording required by the providers, kept verbatim in English
// (it is the providers' own text). The UI shows a translation next to it.
// Sources: https://developer.themoviedb.org/docs/faq ("What are the
// attribution requirements?") and https://thetvdb.com/api-information
// ("Attribution"). See docs/PROVIDER_LOGOS.md.

/** TMDB: required notice, shown in an About/Credits section with the TMDB logo. */
export const TMDB_NOTICE =
	'This product uses the TMDB API but is not endorsed or certified by TMDB.';

/** TheTVDB: suggested attribution, with a direct link to TheTVDB.com. */
export const TVDB_NOTICE =
	'Metadata provided by TheTVDB. Please consider adding missing information or subscribing.';
export const TVDB_SUBSCRIBE_URL = 'https://thetvdb.com/subscribe';
