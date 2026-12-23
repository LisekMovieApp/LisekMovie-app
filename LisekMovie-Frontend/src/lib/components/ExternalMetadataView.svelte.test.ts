// Faza 50 — "Dane z wtyczek": loaded when opened, grouped by plugin, the
// payload shown as text; the switches for the kinds that cost a request.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/svelte';
import ExternalMetadataView from './ExternalMetadataView.svelte';
import ExtendedMetadataPanel from './ExtendedMetadataPanel.svelte';

const api = vi.hoisted(() => ({
	fetchExternalMetadata: vi.fn(),
	fetchExtendedCategories: vi.fn(),
	saveExtendedCategories: vi.fn()
}));

vi.mock('$lib/auth', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/auth')>();
	return { ...actual, getSessionCookieClientSide: () => 'tok' };
});
vi.mock('$lib/admin/externalMetadata', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/admin/externalMetadata')>();
	return { ...actual, ...api };
});

const wait = () => new Promise((resolve) => setTimeout(resolve, 0));
const entry = (provider: string, kind: string, payload: unknown) => ({
	provider,
	provider_name: provider.toUpperCase(),
	kind,
	locale: 'pl',
	schema_version: 1,
	fetched_at: '2026-12-23T12:00:00Z',
	expires_at: '2027-01-22T12:00:00Z',
	payload
});

beforeEach(() => {
	Object.values(api).forEach((mock) => mock.mockReset());
});

describe('ExternalMetadataView', () => {
	it('loads on opening and shows markup as text', async () => {
		api.fetchExternalMetadata.mockResolvedValue([
			entry('omdb', 'ratings', { metascore: 73 }),
			entry('tmdb', 'videos', [{ name: '<img src=x onerror=alert(1)>' }]),
			entry('tmdb', 'from_the_future', {})
		]);
		const { container } = render(ExternalMetadataView, { itemId: 'm1' });
		expect(api.fetchExternalMetadata).not.toHaveBeenCalled();
		const details = container.querySelector('details')!;
		details.open = true;
		await fireEvent(details, new Event('toggle'));
		await wait();
		expect(api.fetchExternalMetadata).toHaveBeenCalledWith('tok', 'm1');
		expect(container.querySelectorAll('section')).toHaveLength(2);
		expect(container.querySelector('img')).toBeNull();
		expect(container.textContent).toContain('<img src=x onerror=alert(1)>');
		expect(container.textContent).toContain('from_the_future');
	});
});

describe('ExtendedMetadataPanel', () => {
	it('switches one kind and keeps the others', async () => {
		const images = { kind: 'images', providers: ['TMDB'], enabled: false };
		const staff = { kind: 'staff', providers: ['X'], enabled: true };
		api.fetchExtendedCategories.mockResolvedValue([images, staff]);
		api.saveExtendedCategories.mockResolvedValue([{ ...images, enabled: true }, staff]);
		render(ExtendedMetadataPanel);
		await wait();
		await fireEvent.click(screen.getByRole('checkbox', { name: /TMDB/ }));
		await wait();
		expect(api.saveExtendedCategories).toHaveBeenCalledWith('tok', ['images', 'staff']);
		expect((screen.getByRole('checkbox', { name: /TMDB/ }) as HTMLInputElement).checked).toBe(true);
	});
});
