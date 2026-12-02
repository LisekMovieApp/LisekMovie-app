// Faza 33 — the home page has no "Biblioteki" row any more (the libraries
// are in the top bar); with no library at all it still says so and sends
// an admin to the library settings.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/svelte';
import HomePage from './+page.svelte';
import { page as mockPage } from '$app/state';

vi.mock('$app/state', async () => {
	const { createMockPageState } = await import('$lib/testing/mockPageState.svelte');
	const { page } = createMockPageState({});
	return { page };
});
vi.mock('$app/paths', () => ({ resolve: (route: string) => route, base: '', assets: '' }));
vi.mock('$lib/auth', () => ({ getSessionCookieClientSide: () => 'tok', buildAuthHeader: () => ({}) }));

const h = vi.hoisted(() => ({ feed: vi.fn(), libraries: vi.fn() }));
vi.mock('$lib/media/api', async (importOriginal) => ({
	...(await importOriginal<typeof import('$lib/media/api')>()),
	fetchHomeFeed: h.feed,
	fetchLibraries: h.libraries
}));
vi.mock('$lib/playback/api', async (importOriginal) => ({
	...(await importOriginal<typeof import('$lib/playback/api')>()),
	fetchMyList: vi.fn(async () => [])
}));
vi.mock('$lib/ebooks/api', async (importOriginal) => ({ ...(await importOriginal<typeof import('$lib/ebooks/api')>()), fetchContinueReading: vi.fn(async () => []) }));
vi.mock('$lib/audiobooks/api', async (importOriginal) => ({ ...(await importOriginal<typeof import('$lib/audiobooks/api')>()), fetchContinueListening: vi.fn(async () => []) }));

const emptyFeed = { hero: null, recently_added: [], top10: [], recommended: [], popular: [] };
const lib = (id: string, name: string, library_type: string) => ({ id, name, library_type });

beforeEach(() => {
	h.feed.mockReset();
	h.libraries.mockReset();
	(mockPage.data as { user: { is_admin: boolean } | null }).user = { is_admin: true };
});

describe('home page', () => {
	it('shows no "Biblioteki" section', async () => {
		h.feed.mockResolvedValue({ ...emptyFeed });
		h.libraries.mockResolvedValue([lib('a', 'Filmy', 'movies'), lib('b', 'E-booki', 'ebooks')]);
		render(HomePage);
		await waitFor(() => expect(h.libraries).toHaveBeenCalled());
		await waitFor(() => expect(screen.getByTestId('home-libraries-hint')).toBeTruthy());
		expect(document.querySelector('section[aria-label="Libraries"], section[aria-label="Biblioteki"]')).toBeNull();
		expect(screen.queryByText('E-booki')).toBeNull();
	});

	it('without any library: the empty state with the way to the settings', async () => {
		h.feed.mockResolvedValue({ ...emptyFeed });
		h.libraries.mockResolvedValue([]);
		render(HomePage);
		const link = await screen.findByRole('link', { name: /librar|bibliotek/i });
		expect(link.getAttribute('href')).toBe('/admin/libraries');
	});
});
