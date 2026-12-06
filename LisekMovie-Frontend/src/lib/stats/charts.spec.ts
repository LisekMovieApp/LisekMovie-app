import { describe, expect, it } from 'vitest';
import { buildSeries, keysBySize } from './charts';
import type { Point } from './api';

const p = (bucket: string, key: string, seconds: number, sessions = 1): Point => ({
	bucket,
	key,
	seconds,
	sessions,
	users: 1
});

describe('chart series', () => {
	it('fills every bucket and keeps the key order', () => {
		const buckets = ['2026-03-28T00:00:00', '2026-03-29T00:00:00', '2026-03-30T00:00:00'];
		const points = [
			p(buckets[0], 'video', 100),
			p(buckets[2], 'video', 50),
			p(buckets[2], 'music', 30),
			p('2025-01-01T00:00:00', 'video', 999)
		];
		const series = buildSeries(
			buckets,
			points,
			['video', 'music'],
			(k) => k.toUpperCase(),
			() => '#fff'
		);
		expect(series.map((s) => [s.key, s.label, s.values])).toEqual([
			['video', 'VIDEO', [100, 0, 50]],
			['music', 'MUSIC', [0, 0, 30]]
		]);
		expect(
			buildSeries(
				buckets,
				points,
				['video'],
				(k) => k,
				() => '',
				(x) => x.sessions
			)[0].values
		).toEqual([1, 0, 1]);
	});

	it('orders keys by their total', () => {
		expect(keysBySize([p('a', 'x', 1), p('b', 'y', 5), p('c', 'x', 1)])).toEqual(['y', 'x']);
	});
});
