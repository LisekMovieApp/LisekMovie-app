// Faza 38 — the leaderboard: rows from the server, the player's own place
// below the top, and switching the period loads the board again.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import Leaderboard from './Leaderboard.svelte';

const row = (rank: number, name: string, score: number) => ({
	rank,
	user_id: `u${rank}`,
	username: name,
	score,
	achieved_at: '2026-12-14T10:00:00Z',
	badges: [],
	avatar_url: null
});

afterEach(() => vi.unstubAllGlobals());

describe('Leaderboard', () => {
	it('lists the top, adds my place below it and reloads for a period', async () => {
		const fetchMock = vi.fn(async (url: string) => {
			const body = {
				rows: [row(1, 'Ala', 90), row(2, 'Ola', 40)],
				me: url.includes('period=all') ? row(17, 'Ja', 3) : null
			};
			return new Response(JSON.stringify(body), { status: 200 });
		});
		vi.stubGlobal('fetch', fetchMock);
		render(Leaderboard, {
			props: { token: 't', game: 'flappy-fox', difficulty: 'normal', mode: 'classic' }
		});
		await waitFor(() => expect(screen.getByText('Ja')).toBeTruthy());
		expect(screen.getByTestId('leaderboard').querySelectorAll('li').length).toBe(4);
		expect(String(fetchMock.mock.calls[0][0])).toContain('/api/games/flappy-fox/board');
		await fireEvent.click(screen.getByRole('button', { name: 'Today' }));
		await waitFor(() => expect(screen.queryByText('Ja')).toBeNull());
		expect(String(fetchMock.mock.calls.at(-1)?.[0])).toContain('period=today');
	});

	it('says when nobody played', async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async () => new Response(JSON.stringify({ rows: [], me: null }), { status: 200 }))
		);
		render(Leaderboard, {
			props: { token: 't', game: 'dlugi-lis', difficulty: 'easy', mode: 'classic' }
		});
		await waitFor(() => expect(screen.getByText('Nobody has played yet.')).toBeTruthy());
	});
});
