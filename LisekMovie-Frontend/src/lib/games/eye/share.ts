/**
 * Faza 38 — Lisie Oko's summary to share: no titles (no spoilers), no
 * emoji; hits and misses as letters so it pastes anywhere.
 */
export function shareText(o: {
	mode: string;
	date: string;
	correct: number;
	total: number;
	score: number;
	results: boolean[];
	label: string;
	points: string;
}): string {
	const marks = o.results.map((r) => (r ? 'X' : '-')).join(' ');
	const head = o.mode === 'daily' ? `${o.label} ${o.date}` : o.label;
	return `${head} · ${o.correct}/${o.total} · ${o.score} ${o.points}\n[${marks}]`;
}

/** Seconds left of a timed round. */
export function secondsLeft(limit: number, startedAt: number, now: number): number {
	return Math.max(0, Math.ceil(limit - (now - startedAt) / 1000));
}
