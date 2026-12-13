/**
 * Faza 37 — shares of direct play, remux and transcoding per application,
 * from the sessions of each (video only).
 */
export interface AppMethodRow {
	app: string;
	method: string;
	sessions: number;
}

export interface MethodShare {
	app: string;
	direct_play: number;
	remux: number;
	transcode: number;
	sessions: number;
}

export function methodShares(rows: AppMethodRow[]): MethodShare[] {
	const by = new Map<string, MethodShare>();
	for (const r of rows) {
		const s = by.get(r.app) ?? { app: r.app, direct_play: 0, remux: 0, transcode: 0, sessions: 0 };
		if (r.method === 'direct_play' || r.method === 'remux' || r.method === 'transcode') s[r.method] += r.sessions;
		s.sessions += r.sessions;
		by.set(r.app, s);
	}
	return [...by.values()]
		.filter((s) => s.sessions > 0)
		.map((s) => ({
			...s,
			direct_play: s.direct_play / s.sessions,
			remux: s.remux / s.sessions,
			transcode: s.transcode / s.sessions
		}))
		.sort((a, b) => b.sessions - a.sessions);
}
