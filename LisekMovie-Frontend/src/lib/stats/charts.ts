/**
 * Faza 35 — API points to chart series: one series per key, one value
 * per bucket of the range (missing buckets are zero).
 */
import type { Point } from './api';
import type { Series } from './TimeChart.svelte';

export function buildSeries(
	buckets: string[],
	points: Point[],
	keys: string[],
	label: (key: string) => string,
	color: (key: string, index: number) => string,
	value: (p: Point) => number = (p) => p.seconds
): Series[] {
	const index = new Map(buckets.map((b, i) => [b, i]));
	return keys.map((key, k) => {
		const values = buckets.map(() => 0);
		for (const p of points) {
			if (p.key !== key) continue;
			const i = index.get(p.bucket);
			if (i !== undefined) values[i] += value(p);
		}
		return { key, label: label(key), color: color(key, k), values };
	});
}

/** Keys of the points, biggest total first. */
export function keysBySize(
	points: Point[],
	value: (p: Point) => number = (p) => p.seconds
): string[] {
	const totals = new Map<string, number>();
	for (const p of points) totals.set(p.key, (totals.get(p.key) ?? 0) + value(p));
	return [...totals.entries()].sort((a, b) => b[1] - a[1]).map(([k]) => k);
}
