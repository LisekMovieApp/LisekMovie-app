import { describe, expect, it } from 'vitest';
import { comicStep, findAll, size } from './api';
import { chapterAt, groupBy, locate } from '$lib/audiobooks/api';
import type { Book } from '$lib/audiobooks/api';
import { setLocale } from '$lib/i18n';

describe('e-book helpers', () => {
	it('turns comic pages in both directions', () => {
		expect(comicStep(0, 10, 'right', false)).toBe(1);
		expect(comicStep(0, 10, 'left', false)).toBe(0);
		expect(comicStep(3, 10, 'left', true)).toBe(4);
		expect(comicStep(9, 10, 'left', true)).toBe(9);
	});

	it('finds text ignoring case', () => {
		expect(findAll('Ala ma kota, KOT ma Alę', 'kot')).toEqual([7, 13]);
		expect(findAll('abc', 'a')).toEqual([]);
	});

	it('formats sizes in the interface language', () => {
		expect(size(512)).toBe('512 B');
		expect(size(1536)).toBe('1.5 KB');
		setLocale('pl');
		expect(size(1536)).toBe('1,5 KB');
		setLocale('en');
	});
});

describe('audiobook helpers', () => {
	const files = [
		{ offset_seconds: 0, duration_seconds: 60 },
		{ offset_seconds: 60, duration_seconds: 100 }
	];

	it('locates book time in files', () => {
		expect(locate(files, 30)).toEqual({ index: 0, inner: 30 });
		expect(locate(files, 61)).toEqual({ index: 1, inner: 1 });
		expect(locate(files, 1000)).toEqual({ index: 1, inner: 100 });
		expect(locate([], 5)).toEqual({ index: -1, inner: 0 });
	});

	it('finds the chapter', () => {
		const chapters = [
			{ title: 'A', start_seconds: 0 },
			{ title: 'B', start_seconds: 50 }
		];
		expect(chapterAt(chapters, 10)).toBe(0);
		expect(chapterAt(chapters, 50)).toBe(1);
	});

	it('groups by series in volume order, books without one last', () => {
		const b = (title: string, series: string | null, series_index: number | null) => ({ title, series, series_index }) as unknown as Book;
		const groups = groupBy([b('Krew elfów', 'Wiedźmin', 3), b('Solaris', null, null), b('Ostatnie życzenie', 'Wiedźmin', 1)], 'series');
		expect(groups.map((g) => g.name)).toEqual(['Wiedźmin', null]);
		expect(groups[0].books.map((x) => x.title)).toEqual(['Ostatnie życzenie', 'Krew elfów']);
	});
});
