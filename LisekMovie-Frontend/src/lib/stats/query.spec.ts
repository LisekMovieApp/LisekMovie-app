import { describe, expect, it } from 'vitest';
import {
	DEFAULT_QUERY,
	apiQuery,
	fold,
	isFiltered,
	matches,
	parseQuery,
	tabSearch,
	toggle,
	viewSearch,
	writeQuery
} from './query';

describe('statistics filters in the URL', () => {
	it('round-trips every filter', () => {
		const q = {
			...DEFAULT_QUERY,
			range: '7d' as const,
			users: ['a1', 'b2'],
			sources: ['tv', 'lib-1'],
			kinds: ['music'],
			methods: ['transcode'],
			granularity: 'week' as const,
			compare: false
		};
		const params = writeQuery(q);
		expect(params.toString()).toBe(
			'range=7d&users=a1%2Cb2&sources=tv%2Clib-1&kinds=music&methods=transcode&granularity=week&compare=0'
		);
		expect(parseQuery(params)).toEqual(q);
	});

	it('leaves defaults out and keeps other parameters (the tab)', () => {
		expect(writeQuery(DEFAULT_QUERY, new URLSearchParams('tab=users&range=7d')).toString()).toBe(
			'tab=users'
		);
	});

	it('takes a custom range only when both dates are valid and in order', () => {
		expect(parseQuery(new URLSearchParams('from=2026-03-01&to=2026-03-31'))).toMatchObject({
			range: '',
			from: '2026-03-01',
			to: '2026-03-31'
		});
		expect(parseQuery(new URLSearchParams('from=2026-03-31&to=2026-03-01')).range).toBe('30d');
		expect(parseQuery(new URLSearchParams('from=x&to=2026-03-01')).range).toBe('30d');
		expect(parseQuery(new URLSearchParams('range=bogus')).range).toBe('30d');
	});

	it('drops malformed values', () => {
		const q = parseQuery(
			new URLSearchParams('users=ok,<script>,ok&methods=transcode,teleport&granularity=year')
		);
		expect(q.users).toEqual(['ok']);
		expect(q.methods).toEqual(['transcode']);
		expect(q.granularity).toBe('');
	});

	it('builds the API query (range or dates, lists, extra)', () => {
		expect(apiQuery(DEFAULT_QUERY)).toBe('range=30d');
		expect(
			apiQuery(
				{ ...DEFAULT_QUERY, range: '', from: '2026-01-01', to: '2026-01-31', users: ['u'] },
				{ limit: '5' }
			)
		).toBe('from=2026-01-01&to=2026-01-31&users=u&limit=5');
	});

	it('knows when something is filtered', () => {
		expect(isFiltered(DEFAULT_QUERY)).toBe(false);
		expect(isFiltered({ ...DEFAULT_QUERY, kinds: ['ebook'] })).toBe(true);
	});

	it('switches tabs and applies saved views without losing filters', () => {
		expect(tabSearch(new URLSearchParams('range=7d'), 'devices')).toBe('range=7d&tab=devices');
		expect(tabSearch(new URLSearchParams('range=7d&tab=devices'), 'overview')).toBe('range=7d');
		expect(viewSearch('range=90d&tab=x', 'tv')).toBe('range=90d&tab=tv');
	});

	it('searches without case and Polish letters', () => {
		expect(fold('Łucja Żółć')).toBe('lucja zolc');
		expect(matches('Łucja', 'luc')).toBe(true);
		expect(matches('Zażółć', 'ZAZOLC')).toBe(true);
		expect(matches('Ola', '')).toBe(true);
		expect(matches('Ola', 'x')).toBe(false);
		expect(toggle(['a'], 'b')).toEqual(['a', 'b']);
		expect(toggle(['a', 'b'], 'a')).toEqual(['b']);
	});
});
