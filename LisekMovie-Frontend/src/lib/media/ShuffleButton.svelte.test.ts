// Faza 36 — the library's "Shuffle": plays a random title (unwatched
// first, or anything), says why it cannot when the library is empty, and
// reports failures instead of doing nothing.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';

const goto = vi.fn();
vi.mock('$app/navigation', () => ({ goto: (...args: unknown[]) => goto(...args) }));
vi.mock('$app/paths', () => ({
	resolve: (path: string, params?: Record<string, string>) => path.replace('[id]', params?.id ?? '')
}));
const toast = vi.fn();
vi.mock('$lib/toast/toast.svelte', () => ({ showToast: (...args: unknown[]) => toast(...args) }));

import ShuffleButton from './ShuffleButton.svelte';

function answer(status: number, body: unknown) {
	return vi.fn(
		async (_input: RequestInfo | URL, _init?: RequestInit) =>
			new Response(JSON.stringify(body), {
				status,
				headers: { 'Content-Type': 'application/json' }
			})
	);
}

describe('ShuffleButton', () => {
	afterEach(() => {
		vi.unstubAllGlobals();
		goto.mockReset();
		toast.mockReset();
	});

	it('plays a random title, unwatched first by default', async () => {
		const fetch = answer(200, {
			item_id: 'ep-7',
			item_type: 'episode',
			title: 'Serial',
			series_id: 's1'
		});
		vi.stubGlobal('fetch', fetch);
		render(ShuffleButton, { props: { libraryId: 'lib-1', total: 12 } });
		const button = screen.getByRole('button', {
			name: /Shuffle: play a random title \(unwatched first\)/
		});
		expect((button as HTMLButtonElement).disabled).toBe(false);
		expect(button.querySelector('svg')).toBeTruthy();
		expect(button.textContent).not.toMatch(/\p{Extended_Pictographic}/u);
		await fireEvent.click(button);
		await waitFor(() => expect(goto).toHaveBeenCalledWith('/watch/ep-7'));
		expect(String(fetch.mock.calls[0][0])).toBe(
			'/api/libraries/lib-1/random?prefer_unwatched=true'
		);
	});

	it('can draw from the whole library', async () => {
		const fetch = answer(200, {
			item_id: 'm1',
			item_type: 'movie',
			title: 'Alfa',
			series_id: null
		});
		vi.stubGlobal('fetch', fetch);
		render(ShuffleButton, { props: { libraryId: 'lib-1', total: 3 } });
		await fireEvent.click(screen.getByRole('button', { name: 'Shuffle options' }));
		await fireEvent.click(screen.getByRole('menuitemradio', { name: 'From the whole library' }));
		await fireEvent.click(screen.getByRole('button', { name: /whole library/ }));
		await waitFor(() => expect(goto).toHaveBeenCalledWith('/watch/m1'));
		expect(String(fetch.mock.calls[0][0])).toContain('prefer_unwatched=false');
	});

	it('is disabled with a reason when the library is empty', () => {
		render(ShuffleButton, { props: { libraryId: 'lib-1', total: 0 } });
		const button = screen.getByRole('button', {
			name: 'There is nothing to play in this library yet.'
		});
		expect((button as HTMLButtonElement).disabled).toBe(true);
		expect(button.getAttribute('title')).toBe('There is nothing to play in this library yet.');
	});

	it('says so when nothing can be drawn, or the request fails', async () => {
		vi.stubGlobal('fetch', answer(404, { error_code: 'nothing_to_shuffle' }));
		render(ShuffleButton, { props: { libraryId: 'lib-1', total: 2 } });
		await fireEvent.click(screen.getAllByRole('button')[0]);
		await waitFor(() =>
			expect(toast).toHaveBeenCalledWith('error', 'There is nothing to play in this library yet.')
		);
		vi.stubGlobal('fetch', answer(500, {}));
		await fireEvent.click(screen.getAllByRole('button')[0]);
		await waitFor(() =>
			expect(toast).toHaveBeenLastCalledWith('error', 'Could not pick a title. Try again.')
		);
		expect(goto).not.toHaveBeenCalled();
	});
});
