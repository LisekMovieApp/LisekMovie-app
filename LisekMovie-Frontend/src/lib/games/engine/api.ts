/**
 * Faza 38 — the games' server calls. Every request carries the session
 * header; errors keep the server's `error_code` and Polish message.
 */
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';

type S = components['schemas'];
export type RunResponse = S['RunResponse'];
export type FinishResponse = S['RunFinishResponse'];
export type BoardResponse = S['BoardResponse'];
export type BoardRow = BoardResponse['rows'][number];
export type MeResponse = S['MeResponse'];
export type PlayerSettings = Required<S['PlayerSettings']>;
export type MetaResponse = S['MetaResponse'];
export type HistoryRow = S['HistoryRow'];
export type Achievement = S['Achievement'];
export type Cosmetic = S['Cosmetic'];
export type GameInfo = S['GameInfo'];

export class GameApiError extends Error {
	constructor(
		readonly status: number,
		readonly code: string | null,
		/** The server's English message, for logs only; the UI translates `code`. */
		readonly serverMessage: string | null,
		/** Faza 42: the id of the request in the server's log (`X-Request-Id`). */
		readonly requestId: string | null = null
	) {
		super(serverMessage ?? `HTTP ${status}`);
	}
}

export async function call<T>(
	token: string,
	path: string,
	method = 'GET',
	body?: unknown
): Promise<T> {
	let response: Response;
	try {
		response = await fetch(path, {
			method,
			headers: {
				...buildAuthHeader(token),
				...(body === undefined ? {} : { 'Content-Type': 'application/json' })
			},
			...(body === undefined ? {} : { body: JSON.stringify(body) })
		});
	} catch {
		throw new GameApiError(0, 'network', null);
	}
	if (!response.ok) {
		const data = (await response.json().catch(() => ({}))) as {
			error_code?: string;
			message?: string;
			request_id?: string;
		};
		throw new GameApiError(
			response.status,
			data.error_code ?? null,
			data.message ?? null,
			data.request_id ?? response.headers?.get('x-request-id') ?? null
		);
	}
	return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}

export const fetchMeta = (token: string) => call<MetaResponse>(token, '/api/games/meta');
export const fetchMe = (token: string) => call<MeResponse>(token, '/api/games/me');
export const saveSettings = (token: string, s: PlayerSettings) =>
	call<PlayerSettings>(token, '/api/games/me/settings', 'PUT', s);

export function startRun(
	token: string,
	game: string,
	difficulty: string,
	mode: string,
	board?: [number, number]
) {
	return call<RunResponse>(token, `/api/games/${encodeURIComponent(game)}/runs`, 'POST', {
		difficulty,
		mode,
		...(board ? { cols: board[0], rows: board[1] } : {})
	});
}

export function finishRun(
	token: string,
	run: string,
	score: number,
	ticks: number,
	inputs: { flaps?: number[]; turns?: [number, number][] }
) {
	return call<FinishResponse>(token, '/api/games/runs/finish', 'POST', {
		run_token: run,
		score,
		ticks,
		...inputs
	});
}

export function fetchBoard(
	token: string,
	game: string,
	difficulty: string,
	mode: string,
	period = 'all',
	limit = 10
) {
	const q = new URLSearchParams({ difficulty, mode, period, limit: String(limit) });
	return call<BoardResponse>(token, `/api/games/${encodeURIComponent(game)}/board?${q}`);
}

export const fetchHistory = (token: string, game?: string, limit = 10) =>
	call<HistoryRow[]>(
		token,
		`/api/games/me/history?${new URLSearchParams({ ...(game ? { game } : {}), limit: String(limit) })}`
	);

export const resetMine = (token: string, game: string | null, confirm: string) =>
	call<{ removed: number }>(token, '/api/games/me/reset', 'POST', { game, confirm });

// Lisie Oko: played on the server, one request per action.
export type EyePool = S['PoolResponse'];
export type EyeSession = S['SessionView'];
export type EyeRound = S['RoundView'];
export type EyeSuggestion = S['SuggestionEntry'];
export type EyeSeasons = S['SeasonEpisodes'][];
export type EyeChoice = S['EyeChoice'];

export const eyePool = (token: string) => call<EyePool>(token, '/api/games/lisie-oko/pool');
export const eyeStart = (token: string, mode: string, difficulty?: string, rounds?: number) =>
	call<EyeSession>(token, '/api/games/lisie-oko/start', 'POST', {
		mode,
		difficulty: difficulty ?? null,
		rounds: rounds ?? null
	});
export const eyeAction = (
	token: string,
	session: string,
	action: 'zoom' | 'skip' | 'next' | 'end' | 'choices'
) =>
	call<EyeSession>(
		token,
		`/api/games/lisie-oko/sessions/${encodeURIComponent(session)}/${action}`,
		'POST'
	);
export const eyeGuess = (
	token: string,
	session: string,
	guess: { kind: string; id: string; season?: number | null; episode?: number | null }
) =>
	call<EyeSession>(
		token,
		`/api/games/lisie-oko/sessions/${encodeURIComponent(session)}/guess`,
		'POST',
		guess
	);
export const eyeSuggest = (token: string, session: string, q: string) =>
	call<EyeSuggestion[]>(
		token,
		`/api/games/lisie-oko/suggest?q=${encodeURIComponent(q)}&token=${encodeURIComponent(session)}`
	);
export const eyeSeasons = (token: string, session: string, seriesId: string) =>
	call<EyeSeasons>(
		token,
		`/api/games/lisie-oko/series/${encodeURIComponent(seriesId)}/seasons?token=${encodeURIComponent(session)}`
	);
