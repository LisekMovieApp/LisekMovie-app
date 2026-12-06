// Faza 34: the provider brand map — every registered provider has a logo
// or a fallback, every logo file in the map exists (in the sources and,
// after `npm run build`, in the built client), aliases resolve.
import { describe, expect, it } from 'vitest';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import {
	LOGO_URLS,
	PROVIDER_BRANDS,
	TMDB_NOTICE,
	groupProviders,
	normalizeProviderKey,
	providerBrand,
	providerGroup,
	providerInitials,
	providerLogoUrl
} from './providers';

const assetsDir = fileURLToPath(new URL('./assets/providers/', import.meta.url));
const frontendRoot = fileURLToPath(new URL('../../', import.meta.url));
const metadataRegistry = join(frontendRoot, '../LisekMovie-Backend/lisek-metadata/src/lib.rs');
const builtAssets = join(frontendRoot, 'build/client/_app/immutable/assets');
// Only a build made after the brand map changed says anything about it.
const freshBuild =
	existsSync(builtAssets) &&
	statSync(builtAssets).mtimeMs >=
		statSync(fileURLToPath(new URL('./providers.ts', import.meta.url))).mtimeMs;

/** Provider keys the backend registers (migration seeds mirror this list). */
const BACKEND_KEYS = [
	'tmdb',
	'tvdb',
	'imdb',
	'omdb',
	'anilist',
	'anidb',
	'anisearch',
	'imvdb',
	'vgmdb',
	'audiodb'
];

describe('provider brand map', () => {
	it('has a brand for every provider the backend registers', () => {
		for (const key of BACKEND_KEYS) expect(PROVIDER_BRANDS[key]?.key, key).toBe(key);
	});

	it.skipIf(!existsSync(metadataRegistry))(
		'matches the backend registry (lisek-metadata PROVIDERS)',
		() => {
			const source = readFileSync(metadataRegistry, 'utf8');
			const keys = [...source.matchAll(/^\s+key: "([a-z0-9_]+)",$/gm)].map((m) => m[1]);
			expect(keys.length).toBeGreaterThan(0);
			expect(keys.sort()).toEqual([...BACKEND_KEYS].sort());
		}
	);

	it('points every logo at an existing, sanitised file', () => {
		const files = readdirSync(assetsDir);
		for (const brand of Object.values(PROVIDER_BRANDS)) {
			if (!brand.logo) continue;
			expect(files, brand.key).toContain(brand.logo);
			expect(brand.logo).toMatch(/^[a-z0-9-]+\.(svg|png)$/);
			expect(LOGO_URLS[brand.logo], brand.key).toBeTruthy();
			expect(providerLogoUrl(brand.key)).toBe(LOGO_URLS[brand.logo]);
		}
		for (const file of files.filter((f) => f.endsWith('.svg'))) {
			const svg = readFileSync(join(assetsDir, file), 'utf8');
			expect(svg, file).not.toMatch(/<script|\son\w+=|javascript:|<foreignObject|<!DOCTYPE/i);
			expect(svg, file).not.toMatch(/(?:href|url\()\s*=?\s*["']?(?!#)https?:/i);
			expect(svg, file).toMatch(/^<svg[^>]*viewBox="/);
			expect(svg.match(/^<svg[^>]*>/)?.[0], file).not.toMatch(/\s(width|height)=/);
		}
	});

	it('every logo file is used by the map (no orphans)', () => {
		const used = new Set(Object.values(PROVIDER_BRANDS).map((b) => b.logo));
		for (const file of readdirSync(assetsDir)) expect(used.has(file), file).toBe(true);
	});

	it.skipIf(!freshBuild)('emits every logo as its own file in the build', () => {
		const built = readdirSync(builtAssets);
		for (const brand of Object.values(PROVIDER_BRANDS)) {
			if (!brand.logo) continue;
			const [stem, ext] = brand.logo.split('.');
			expect(
				built.some((f) => f.startsWith(`${stem}.`) && f.endsWith(`.${ext}`)),
				brand.logo
			).toBe(true);
		}
	});

	it('falls back (no logo) only for OMDb', () => {
		const withoutLogo = Object.values(PROVIDER_BRANDS)
			.filter((b) => !b.logo)
			.map((b) => b.key);
		expect(withoutLogo).toEqual(['omdb']);
		expect(providerLogoUrl('omdb')).toBeNull();
	});

	it('resolves name variants and case', () => {
		for (const v of ['tvdb', 'TVDB', 'TheTVDB', 'thetvdb', ' The-TVDB '])
			expect(normalizeProviderKey(v)).toBe('tvdb');
		expect(providerBrand('TheAudioDB')?.key).toBe('audiodb');
		expect(providerBrand('The Movie Database')?.key).toBe('tmdb');
		expect(providerBrand('aniDB')?.key).toBe('anidb');
		expect(providerBrand('IMDb')?.key).toBe('imdb');
		expect(providerBrand('unknown-source')).toBeNull();
		expect(providerBrand('')).toBeNull();
		expect(providerLogoUrl(null)).toBeNull();
	});

	it('makes initials for the fallback tile', () => {
		expect(providerInitials('OMDb')).toBe('OM');
		expect(providerInitials('My Source')).toBe('MS');
		expect(providerInitials('  ')).toBe('?');
	});

	it('groups providers by what they cover', () => {
		expect(providerGroup(['movies', 'series', 'anime'])).toBe('video');
		expect(providerGroup(['anime'])).toBe('anime');
		expect(providerGroup(['music_videos'])).toBe('music_videos');
		expect(providerGroup(['music'])).toBe('music');
		expect(providerGroup(['games'])).toBe('games');
		const groups = groupProviders([
			{ key: 'a', covers: ['music'] },
			{ key: 'b', covers: ['movies'] },
			{ key: 'c', covers: ['anime'] }
		]);
		expect(groups.map((g) => g.group)).toEqual(['video', 'anime', 'music']);
	});

	it('keeps TMDB’s required notice verbatim', () => {
		expect(TMDB_NOTICE).toBe(
			'This product uses the TMDB API but is not endorsed or certified by TMDB.'
		);
	});
});
