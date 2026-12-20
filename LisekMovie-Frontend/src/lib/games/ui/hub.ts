/**
 * Faza 42 — the games page's data, tolerant of missing pieces: a record,
 * a date or a whole section may be absent (an older server, an account
 * with no games, a failed request) and the page still renders.
 */
import { GameApiError, type MeResponse, type MetaResponse } from '../engine/api';

type Rec = MeResponse['records'][number];
type Unlocked = MeResponse['achievements'][number];

/** The player's best board of one game, or nothing. */
export function bestRecord(
	records: readonly Rec[] | null | undefined,
	game: string
): Rec | undefined {
	return [...(records ?? [])]
		.filter((r) => r.game_key === game)
		.sort((a, b) => (b.best ?? 0) - (a.best ?? 0))[0];
}

/** A score for the page: a dash when there is none. */
export const scoreText = (n: number | null | undefined) =>
	typeof n === 'number' ? String(n) : '—';

/** The newest achievements, with their descriptions from the catalogue. */
export function recentAchievements(
	unlocked: readonly Unlocked[] | null | undefined,
	catalogue: MetaResponse['achievements'] | null | undefined,
	count = 6
) {
	return [...(unlocked ?? [])]
		.sort((a, b) => (b.unlocked_at ?? '').localeCompare(a.unlocked_at ?? ''))
		.slice(0, count)
		.map((u) => catalogue?.find((a) => a.key === u.achievement))
		.filter((a) => a !== undefined);
}

/** What a failed section shows and what "copy details" puts on the clipboard. */
export interface SectionFailure {
	code: string;
	details: string;
}

export function failure(error: unknown, endpoint: string, now = new Date()): SectionFailure {
	const e = error instanceof GameApiError ? error : null;
	const code = e
		? e.status
			? `HTTP ${e.status}${e.code ? ` ${e.code}` : ''}`
			: (e.code ?? 'network')
		: 'error';
	const details = [
		`endpoint: GET ${endpoint}`,
		`status: ${e?.status ?? '-'}`,
		`error_code: ${e?.code ?? '-'}`,
		`request_id: ${e?.requestId ?? '-'}`,
		`time: ${now.toISOString()}`
	].join('\n');
	return { code, details };
}
