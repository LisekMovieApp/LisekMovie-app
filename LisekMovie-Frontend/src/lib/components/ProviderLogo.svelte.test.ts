// Faza 34: the provider logo tile — logo vs. initials fallback, alias
// mapping, alt/aria text, link attributes, lazy loading, dimming.
import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/svelte';
import ProviderLogo from './ProviderLogo.svelte';

describe('ProviderLogo', () => {
	it('renders the logo image with alt text, size and lazy loading', () => {
		render(ProviderLogo, { props: { provider: 'tmdb' } });
		const img = screen.getByRole('img', { name: 'TMDB logo' }) as HTMLImageElement;
		expect(img.tagName).toBe('IMG');
		expect(img.getAttribute('src')).toMatch(/tmdb.*\.svg/);
		expect(img.getAttribute('loading')).toBe('lazy');
		expect(img.getAttribute('decoding')).toBe('async');
		expect(img.getAttribute('width')).toBe('112');
		expect(img.getAttribute('height')).toBe('63');
		expect(img.className).toContain('object-contain');
		expect(screen.queryByRole('link')).toBeNull();
	});

	it('maps name variants to the same logo', () => {
		render(ProviderLogo, { props: { provider: 'TheTVDB' } });
		const img = screen.getByRole('img', { name: 'TheTVDB logo' });
		expect(img.getAttribute('src')).toMatch(/thetvdb.*\.png/);
	});

	it('shows an initials tile for a provider without a logo', () => {
		render(ProviderLogo, { props: { provider: 'omdb' } });
		const tile = screen.getByRole('img', { name: 'OMDb logo' });
		expect(tile.tagName).toBe('SPAN');
		expect(tile.textContent).toBe('OM');
		expect(tile.dataset.fallback).toBe('true');
	});

	it('uses the given name for an unknown provider', () => {
		render(ProviderLogo, { props: { provider: 'my_source', name: 'My Source' } });
		expect(screen.getByRole('img', { name: 'My Source logo' }).textContent).toBe('MS');
	});

	it('links to the provider site in a new tab with an accessible label', () => {
		render(ProviderLogo, { props: { provider: 'anilist', link: true, size: 'lg' } });
		const link = screen.getByRole('link', { name: 'AniList website, opens in a new tab' });
		expect(link.getAttribute('href')).toBe('https://anilist.co');
		expect(link.getAttribute('target')).toBe('_blank');
		expect(link.getAttribute('rel')).toBe('noopener noreferrer');
		const img = link.querySelector('img');
		expect(img?.getAttribute('width')).toBe('160');
	});

	it('picks the tile background per logo and dims a disabled plugin', () => {
		const { container } = render(ProviderLogo, { props: { provider: 'vgmdb', disabled: true } });
		const tile = container.querySelector('.provider-tile') as HTMLElement;
		expect(tile.className).toContain('bg-neutral-100');
		expect(tile.className).toContain('opacity-40');
		expect(tile.querySelector('img')?.dataset.tone).toBe('light');
	});
});
