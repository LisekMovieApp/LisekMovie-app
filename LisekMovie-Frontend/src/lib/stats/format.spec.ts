import { afterEach, describe, expect, it } from 'vitest';
import { setLocale } from '$lib/i18n';
import {
	bucketLabel,
	change,
	formatBytes,
	formatChange,
	formatCompact,
	formatDuration,
	formatPercent,
	niceTicks
} from './format';

describe('statistics formatting', () => {
	afterEach(() => setLocale('en'));

	it('writes durations in Polish', () => {
		setLocale('pl');
		expect(formatDuration(12 * 3600 + 40 * 60)).toBe('12 godz. 40 min');
		expect(formatDuration(3600)).toBe('1 godz.');
		expect(formatDuration(40 * 60 + 5)).toBe('40 min');
		expect(formatDuration(45)).toBe('45 s');
		expect(formatDuration(0)).toBe('0 s');
		expect(formatDuration(Number.NaN)).toBe('0 s');
		expect(formatDuration(3 * 86400 + 4 * 3600)).toBe('3 dni 4 godz.');
	});

	it('writes durations in English', () => {
		setLocale('en');
		expect(formatDuration(12 * 3600 + 40 * 60)).toBe('12 h 40 min');
	});

	it('writes compact numbers and shares the Polish way', () => {
		setLocale('pl');
		expect(formatCompact(1200).replace(/\s/g, ' ')).toBe('1,2 tys.');
		expect(formatPercent(0.42)).toMatch(/^42\s?%$/);
		expect(formatBytes(3.4 * 1024 ** 3)).toBe('3,4 GB');
		expect(formatBytes(0)).toBe('0 B');
	});

	it('computes the change against the previous period', () => {
		expect(change(112, 100)).toBeCloseTo(0.12);
		expect(change(5, 0)).toBeNull();
		expect(formatChange(0.12)).toBe('+12%');
		expect(formatChange(-0.084)).toBe('−8%');
		expect(formatChange(0.001)).toBe('0%');
	});

	it('makes round axis ticks', () => {
		expect(niceTicks(9.3)).toEqual([0, 2.5, 5, 7.5, 10]);
		expect(niceTicks(0)).toEqual([0]);
		expect(niceTicks(1000).at(-1)).toBeGreaterThanOrEqual(1000);
	});

	it('labels buckets by granularity', () => {
		setLocale('en');
		expect(bucketLabel('2026-03-30T00:00:00', 'day')).toMatch(/30/);
		expect(bucketLabel('2026-03-01T00:00:00', 'month')).toMatch(/2026/);
	});
});
