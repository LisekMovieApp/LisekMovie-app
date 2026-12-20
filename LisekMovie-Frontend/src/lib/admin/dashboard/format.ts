/**
 * Faza 43 — what the main panel shows, as pure functions (tested in
 * `format.spec.ts`): what a session does, which icon an app gets, how full
 * a disk is, the points of a sparkline, the plain words for a known error.
 */
import type { IconName } from '$lib/components/Icon.svelte';
import type { ErrorGroup, SessionCard } from './api';

/** The icon of an app or platform. */
export function appIcon(app: string, platform: string): IconName {
	const a = app.toLowerCase();
	const p = platform.toLowerCase();
	if (a === 'androidtv' || a.includes('tv') || p.includes('tv')) return 'tv';
	if (a === 'android' || a === 'ios' || p === 'android' || p === 'ios') return 'smartphone';
	if (a === 'web') return 'globe';
	if (a === 'desktop' || ['windows', 'linux', 'macos'].includes(p)) return 'monitor';
	return 'monitor';
}

/** The icon of what a session plays. */
export function kindIcon(kind: string | null | undefined): IconName {
	switch (kind) {
		case 'movie':
		case 'episode':
			return 'film';
		case 'concert':
			return 'concert';
		case 'music':
			return 'music';
		case 'audiobook':
			return 'headphones';
		case 'ebook':
			return 'book';
		case 'tv':
		case 'iptv':
			return 'tv';
		default:
			return 'monitor';
	}
}

/** An i18n key and its parameters for "what this session does". */
export function doing(s: Pick<SessionCard, 'kind' | 'title' | 'subtitle' | 'game_key'>): {
	key: string;
	params: Record<string, string>;
} {
	const title = s.title ?? '';
	switch (s.kind) {
		case 'movie':
			return { key: 'dashboard.online.doing.movie', params: { title } };
		case 'episode':
			return { key: 'dashboard.online.doing.episode', params: { title, series: s.subtitle ?? '' } };
		case 'concert':
			return { key: 'dashboard.online.doing.concert', params: { title } };
		case 'music':
			return { key: 'dashboard.online.doing.music', params: { title, artist: s.subtitle ?? '' } };
		case 'audiobook':
			return { key: 'dashboard.online.doing.audiobook', params: { title } };
		case 'ebook':
			return { key: 'dashboard.online.doing.ebook', params: { title } };
		case 'tv':
		case 'iptv':
			return { key: 'dashboard.online.doing.tv', params: { title } };
	}
	if (s.game_key) return { key: 'dashboard.online.doing.game', params: { game: s.game_key } };
	return { key: 'dashboard.online.doing.browsing', params: {} };
}

/** Playing, paused or idle: video and audio report a pause. */
export function playState(s: Pick<SessionCard, 'kind' | 'paused'>): 'playing' | 'paused' | 'idle' {
	if (!s.kind) return 'idle';
	return s.paused ? 'paused' : 'playing';
}

/** 0..100 of the position, or null without a length. */
export function progress(
	position: number | null | undefined,
	duration: number | null | undefined
): number | null {
	if (!position || !duration || duration <= 0) return null;
	return Math.max(0, Math.min(100, (position / duration) * 100));
}

/** `1:02:03` or `4:05`. */
export function clock(seconds: number | null | undefined): string {
	const s = Math.max(0, Math.floor(seconds ?? 0));
	const h = Math.floor(s / 3600);
	const m = Math.floor((s % 3600) / 60);
	const r = s % 60;
	const two = (n: number) => String(n).padStart(2, '0');
	return h > 0 ? `${h}:${two(m)}:${two(r)}` : `${m}:${two(r)}`;
}

/** The commands a card offers, and whether this app can do each. */
export function commandAvailable(
	card: Pick<SessionCard, 'connected' | 'commands'>,
	command: string
): boolean {
	return card.connected && card.commands.includes(command);
}

/** Filter by account or device, case and accent insensitive. */
export function matches(card: SessionCard, query: string): boolean {
	const q = fold(query.trim());
	if (!q) return true;
	return [card.username, card.device_name ?? '', card.app, card.platform, card.title ?? ''].some(
		(v) => fold(v).includes(q)
	);
}

function fold(s: string): string {
	return s
		.toLowerCase()
		.normalize('NFD')
		.replace(/[\u0300-\u036f]/g, '')
		.replace(/ł/g, 'l');
}

/** `ok` under `warn` %, `warn`, `critical` from `critical` %. */
export function diskLevel(
	total: number,
	available: number,
	warn = 85,
	critical = 95
): 'ok' | 'warn' | 'critical' {
	if (total <= 0) return 'ok';
	const used = ((total - available) / total) * 100;
	if (used >= critical) return 'critical';
	if (used >= warn) return 'warn';
	return 'ok';
}

/** SVG points (`x,y x,y`) of values on a `width`×`height` box, 0..max upwards. */
export function sparkline(values: number[], width: number, height: number, max?: number): string {
	if (values.length === 0) return '';
	const top = Math.max(max ?? Math.max(...values), 1e-9);
	const step = values.length > 1 ? width / (values.length - 1) : 0;
	return values
		.map((v, i) => {
			const x = values.length > 1 ? i * step : width;
			const y = height - (Math.max(0, Math.min(v, top)) / top) * height;
			return `${round(x)},${round(y)}`;
		})
		.join(' ');
}

const round = (n: number) => Math.round(n * 10) / 10;

/** Bytes per second as `12.3 MB/s`. */
export function rate(bytesPerSecond: number): string {
	const units = ['B/s', 'kB/s', 'MB/s', 'GB/s'];
	let v = bytesPerSecond;
	let u = 0;
	while (v >= 1000 && u < units.length - 1) {
		v /= 1000;
		u++;
	}
	return `${v >= 100 || u === 0 ? Math.round(v) : v.toFixed(1)} ${units[u]}`;
}

/** The plain-words key of a known error (`dashboard.errors.code.<code>`), else null. */
export function errorExplanation(group: Pick<ErrorGroup, 'code'>): string | null {
	return group.code ? `dashboard.errors.code.${group.code}` : null;
}

/** What "Kopiuj" puts on the clipboard. */
export function errorDetails(group: ErrorGroup): string {
	const lines = [
		`[${group.level.toUpperCase()}] ${group.source} · ${group.target}`,
		group.message,
		`count: ${group.count}`,
		`first: ${group.first_at}`,
		`last: ${group.last_at}`
	];
	for (const [k, v] of Object.entries(group.fields ?? {})) lines.push(`${k}: ${String(v)}`);
	return lines.join('\n');
}

/** Groups to show: not hidden, noise only when asked, matching the filters. */
export function visibleErrors(
	groups: ErrorGroup[],
	options: { hidden: string[]; showNoise: boolean; level: 'all' | 'error' | 'warn'; source: string }
): ErrorGroup[] {
	return groups.filter(
		(g) =>
			!options.hidden.includes(g.key) &&
			(options.showNoise || !g.noise) &&
			(options.level === 'all' || g.level === options.level) &&
			(options.source === 'all' || g.source === options.source)
	);
}
