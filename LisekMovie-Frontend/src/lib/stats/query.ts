/**
 * Faza 35 — the statistics page's filters, kept in the URL so a view can
 * be linked and saved: parsing and writing the query string, the API
 * query of each section, and the search used by the pickers (case and
 * Polish letters do not matter).
 */

export const RANGES = ['today', '7d', '30d', '90d', '365d'] as const;
export type RangeKey = (typeof RANGES)[number];
export const GRANULARITIES = ['hour', 'day', 'week', 'month'] as const;
export type GranularityKey = (typeof GRANULARITIES)[number];
export const METHODS = ['direct_play', 'remux', 'transcode'] as const;
export const SECTIONS = [
	'overview',
	'content',
	'users',
	'when',
	'devices',
	'apps',
	'logins',
	'tv',
	'library',
	'games',
	'server'
] as const;
export type Section = (typeof SECTIONS)[number];

export interface StatsQuery {
	/** A preset, or '' with `from`/`to`. */
	range: RangeKey | '';
	/** `YYYY-MM-DD`, inclusive (custom range). */
	from: string;
	to: string;
	users: string[];
	/** Library ids and `tv` (own channels). */
	sources: string[];
	kinds: string[];
	platforms: string[];
	devices: string[];
	browsers: string[];
	methods: string[];
	/** Faza 37: applications (`web`, `android`, `androidtv`, `desktop`, `ios`, `api`, `unknown`). */
	apps: string[];
	granularity: GranularityKey | '';
	/** Show the change against the previous period. */
	compare: boolean;
}

export const DEFAULT_QUERY: StatsQuery = {
	range: '30d',
	from: '',
	to: '',
	users: [],
	sources: [],
	kinds: [],
	platforms: [],
	devices: [],
	browsers: [],
	methods: [],
	apps: [],
	granularity: '',
	compare: true
};

const LISTS = [
	'users',
	'sources',
	'kinds',
	'platforms',
	'devices',
	'browsers',
	'methods',
	'apps'
] as const;
const DATE = /^\d{4}-\d{2}-\d{2}$/;
const TOKEN = /^[A-Za-z0-9_-]{1,64}$/;

function split(value: string | null): string[] {
	if (!value) return [];
	return [
		...new Set(
			value
				.split(',')
				.map((v) => v.trim())
				.filter((v) => TOKEN.test(v))
		)
	].slice(0, 100);
}

/** The filters in a URL (unknown or malformed values fall back to the defaults). */
export function parseQuery(params: URLSearchParams): StatsQuery {
	const q: StatsQuery = {
		...DEFAULT_QUERY,
		users: [],
		sources: [],
		kinds: [],
		platforms: [],
		devices: [],
		browsers: [],
		methods: [],
		apps: []
	};
	const from = params.get('from') ?? '';
	const to = params.get('to') ?? '';
	if (DATE.test(from) && DATE.test(to) && from <= to) {
		q.range = '';
		q.from = from;
		q.to = to;
	} else {
		const range = params.get('range');
		if (range && (RANGES as readonly string[]).includes(range)) q.range = range as RangeKey;
	}
	for (const key of LISTS) q[key] = split(params.get(key));
	q.methods = q.methods.filter((m) => (METHODS as readonly string[]).includes(m));
	const g = params.get('granularity');
	if (g && (GRANULARITIES as readonly string[]).includes(g)) q.granularity = g as GranularityKey;
	q.compare = params.get('compare') !== '0';
	return q;
}

/** The filters as URL parameters, defaults left out (short, shareable links). */
export function writeQuery(
	q: StatsQuery,
	base: URLSearchParams = new URLSearchParams()
): URLSearchParams {
	const out = new URLSearchParams(base);
	for (const key of ['range', 'from', 'to', 'granularity', 'compare', ...LISTS]) out.delete(key);
	if (q.range === '' && q.from && q.to) {
		out.set('from', q.from);
		out.set('to', q.to);
	} else if (q.range && q.range !== DEFAULT_QUERY.range) {
		out.set('range', q.range);
	}
	for (const key of LISTS) if (q[key].length) out.set(key, q[key].join(','));
	if (q.granularity) out.set('granularity', q.granularity);
	if (!q.compare) out.set('compare', '0');
	return out;
}

/** The query string the API takes (without `?`), plus `extra` parameters. */
export function apiQuery(q: StatsQuery, extra: Record<string, string> = {}): string {
	const out = new URLSearchParams();
	if (q.range === '' && q.from && q.to) {
		out.set('from', q.from);
		out.set('to', q.to);
	} else {
		out.set('range', q.range || DEFAULT_QUERY.range);
	}
	for (const key of LISTS) if (q[key].length) out.set(key, q[key].join(','));
	if (q.granularity) out.set('granularity', q.granularity);
	for (const [key, value] of Object.entries(extra)) out.set(key, value);
	return out.toString();
}

/** Anything narrowed beyond the default range? */
export function isFiltered(q: StatsQuery): boolean {
	return LISTS.some((key) => q[key].length > 0) || q.granularity !== '';
}

/** The filters only (for saved views): no section, no other parameters. */
export function viewQuery(q: StatsQuery): string {
	return writeQuery(q).toString();
}

/** Lower case, without diacritics (ł → l too): "Łucja" matches "lucja". */
export function fold(value: string): string {
	return value.toLocaleLowerCase('pl').replaceAll('ł', 'l').normalize('NFD').replace(/[̀-ͯ]/g, '');
}

/** Does `text` contain `search` (folded)? Empty search matches everything. */
export function matches(text: string, search: string): boolean {
	const needle = fold(search.trim());
	return needle === '' || fold(text).includes(needle);
}

/** Adds or removes one value of a multi-select. */
export function toggle(list: string[], value: string): string[] {
	return list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
}

/** The URL search after switching to `tab` (the filters stay). */
export function tabSearch(current: URLSearchParams, tab: Section): string {
	const out = new URLSearchParams(current);
	if (tab === 'overview') out.delete('tab');
	else out.set('tab', tab);
	return out.toString();
}

/** The URL search of a saved view, keeping the open tab. */
export function viewSearch(view: string, tab: Section): string {
	const out = new URLSearchParams(view);
	out.delete('tab');
	if (tab !== 'overview') out.set('tab', tab);
	return out.toString();
}
