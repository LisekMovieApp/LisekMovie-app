// Faza 31 — a library list whose requests hang (a busy connection, a
// sleeping server) ends with "the server did not answer" and a retry
// button instead of a skeleton until F5; the retry loads the list. Leaving
// the page aborts its requests. Uses the real API helpers over a stubbed
// fetch, so the 20 s limit itself is what is tested.
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { flushSync } from 'svelte';
import { render, screen, fireEvent } from '@testing-library/svelte';
import LibraryPage from './+page.svelte';
import { page as mockPage } from '$app/state';

vi.mock('$app/state', async () => {
	const { createMockPageState } = await import('$lib/testing/mockPageState.svelte');
	const { page } = createMockPageState({ id: 'lib-s' });
	return { page };
});
vi.mock('$app/paths', () => ({
	resolve: (route: string, params?: Record<string, string>) =>
		route.replace(/\[(\w+)\]/g, (_match, key: string) => params?.[key] ?? ''),
	base: '',
	assets: ''
}));

const library = { id: 'lib-s', name: 'Seriale', library_type: 'tv_shows' };
const item = {
	id: 'show-1',
	item_type: 'series',
	title: 'Lisek Show',
	year: 2024,
	overview: null,
	season: null,
	episode: null,
	poster_url: '/api/media/show-1/poster',
	backdrop_url: '/api/media/show-1/backdrop',
	logo_url: '/api/media/show-1/logo',
	badge: null
};

let hang = true;
const seen: { url: string; signal: AbortSignal | null | undefined }[] = [];

function answer(url: string): unknown {
	if (url.includes('/items')) return { library, items: [item], total: 1, page: 1, page_size: 100 };
	if (url.includes('/letters')) return { letters: [] };
	return { library, items: url.includes('/collections') ? [] : [item] };
}

beforeEach(() => {
	vi.useFakeTimers();
	hang = true;
	seen.length = 0;
	document.cookie = 'lisek_session=test-token; Path=/';
	(mockPage.params as { id: string }).id = 'lib-s';
	vi.stubGlobal(
		'fetch',
		vi.fn((url: string, init: RequestInit = {}) => {
			seen.push({ url, signal: init.signal });
			if (!hang) return Promise.resolve(new Response(JSON.stringify(answer(url)), { status: 200 }));
			return new Promise((_resolve, reject) => {
				init.signal?.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')));
			});
		})
	);
});

afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

describe('library list that does not answer', () => {
	it('shows the timeout and a retry that loads the list', async () => {
		render(LibraryPage);
		flushSync();
		expect(screen.queryByTestId('list-error')).toBeNull();
		await vi.advanceTimersByTimeAsync(20_100);
		flushSync();
		const error = screen.getByTestId('list-error');
		expect(error.textContent).toContain('20');
		expect(seen.every((r) => r.signal?.aborted)).toBe(true);
		hang = false;
		await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
		await vi.advanceTimersByTimeAsync(50);
		flushSync();
		expect(screen.queryByTestId('list-error')).toBeNull();
		expect(screen.getAllByText('Lisek Show').length).toBeGreaterThan(0);
	});

	it('leaving the page aborts its requests', async () => {
		const view = render(LibraryPage);
		flushSync();
		await vi.advanceTimersByTimeAsync(10);
		const open = seen.filter((r) => r.url.startsWith('/api/libraries/lib-s/'));
		expect(open.length).toBeGreaterThanOrEqual(3);
		view.unmount();
		expect(open.every((r) => r.signal?.aborted)).toBe(true);
	});
});
