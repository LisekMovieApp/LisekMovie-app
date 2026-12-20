// Faza 42 — the games page loads its halves on their own: a failing
// /api/games/me (HTTP 500, as after the Faza 38-41 upgrade) leaves the games
// playable, says so in its own section with the error code and the request
// id for the administrator, and "try again" reloads only that section.
// Missing values (a record, a date) render as a dash, not as a crash.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import GamesHub from './GamesHub.svelte';
import { bestRecord, failure, recentAchievements, scoreText } from './hub';
import { GameApiError } from '../engine/api';

const meta = {
	games: [
		{ key: 'flappy-fox', enabled: true },
		{ key: 'dlugi-lis', enabled: true },
		{ key: 'lisie-oko', enabled: false }
	],
	achievements: [{ key: 'flappy_first', icon: 'star', tier: 'bronze' }],
	cosmetics: []
};

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
	new Response(JSON.stringify(body), {
		status,
		headers: { 'Content-Type': 'application/json', ...headers }
	});

afterEach(() => vi.unstubAllGlobals());

describe('GamesHub', () => {
	it('keeps the games playable when /api/games/me fails, and retries only that part', async () => {
		let meCalls = 0;
		const fetchMock = vi.fn(async (url: string) => {
			if (url.endsWith('/api/games/meta')) return json(meta);
			meCalls += 1;
			if (meCalls === 1) {
				return json({ error_code: 'internal_error', request_id: '0123456789abcdef' }, 500);
			}
			return json({
				settings: {},
				achievements: [{ achievement: 'flappy_first', unlocked_at: null, source: 'backfill' }],
				records: [
					{ game_key: 'flappy-fox', difficulty: 'normal', mode: 'classic', best: null, runs: 2 }
				],
				progress: {}
			});
		});
		vi.stubGlobal('fetch', fetchMock);
		render(GamesHub, { props: { token: 't' } });

		// The games list and the play buttons do not wait for the player's data.
		await waitFor(() => expect(screen.getByTestId('open-flappy-fox')).toBeTruthy());
		expect(screen.getByTestId('open-dlugi-lis')).toBeTruthy();
		expect(screen.queryByTestId('open-lisie-oko')).toBeNull();
		const error = await screen.findByTestId('games-me-error');
		expect(error.textContent).toContain('HTTP 500 internal_error');
		expect(screen.queryByTestId('games-list-error')).toBeNull();
		expect(screen.getByTestId('best-flappy-fox').textContent).toBe('—');

		// "Try again" asks for /api/games/me only; a record with no score and an
		// achievement with no date render without errors.
		const metaCalls = fetchMock.mock.calls.filter(([u]) => String(u).endsWith('/meta')).length;
		await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
		await waitFor(() => expect(meCalls).toBe(2));
		await waitFor(() => expect(screen.getByTestId('best-flappy-fox').textContent).toContain('— ('));
		expect(screen.queryByTestId('games-me-error')).toBeNull();
		expect(fetchMock.mock.calls.filter(([u]) => String(u).endsWith('/meta')).length).toBe(
			metaCalls
		);
	});

	it('offers the games even when the list of games fails', async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async (url: string) =>
				url.endsWith('/api/games/meta')
					? json({ error_code: 'internal_error' }, 503, { 'x-request-id': 'feedfacecafebeef' })
					: json({ settings: {}, achievements: [], records: [], progress: {} })
			)
		);
		render(GamesHub, { props: { token: 't' } });
		await screen.findByTestId('games-list-error');
		expect(screen.getByTestId('open-flappy-fox')).toBeTruthy();
		expect(screen.getByTestId('open-lisie-oko')).toBeTruthy();
	});
});

describe('hub helpers', () => {
	it('tolerates missing values', () => {
		expect(bestRecord(null, 'flappy-fox')).toBeUndefined();
		expect(scoreText(null)).toBe('—');
		expect(scoreText(0)).toBe('0');
		const rows = [
			{
				game_key: 'flappy-fox',
				difficulty: 'normal',
				mode: 'classic',
				best: null as unknown as number,
				runs: 1
			},
			{ game_key: 'flappy-fox', difficulty: 'hard', mode: 'classic', best: 12, runs: 1 }
		];
		expect(bestRecord(rows, 'flappy-fox')?.best).toBe(12);
		const unlocked = [
			{ achievement: 'a', unlocked_at: null as unknown as string, source: 'game' },
			{ achievement: 'b', unlocked_at: '2026-12-20T10:00:00Z', source: 'game' }
		];
		const catalogue = [{ key: 'a' }, { key: 'b' }] as never;
		expect(recentAchievements(unlocked, catalogue).map((a) => a.key)).toEqual(['b', 'a']);
		expect(recentAchievements(undefined, undefined)).toEqual([]);
	});

	it('puts what the administrator needs into the details', () => {
		const f = failure(
			new GameApiError(500, 'internal_error', 'x', 'abc123'),
			'/api/games/me',
			new Date('2026-12-20T19:13:45Z')
		);
		expect(f.code).toBe('HTTP 500 internal_error');
		expect(f.details).toContain('endpoint: GET /api/games/me');
		expect(f.details).toContain('request_id: abc123');
		expect(f.details).toContain('time: 2026-12-20T19:13:45.000Z');
		expect(failure(new GameApiError(0, 'network', null), '/api/games/me').code).toBe('network');
	});
});
