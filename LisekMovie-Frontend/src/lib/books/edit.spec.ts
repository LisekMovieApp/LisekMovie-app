// Faza 33 — the book editor's checks before anything is sent.
import { describe, it, expect } from 'vitest';
import { changedFields, chaptersFrom, coverFileProblem, formOf, formatClock, normalize, parseClock, validate } from './edit';

const book = { id: 'b', title: 'Lalka', author: 'Prus', year: 1890, series_index: null, narrator: null, description: '', genre: null, language: 'pl', publisher: null, isbn: null, series: null };

describe('book form', () => {
	it('starts from the book and normalizes empty text and numbers', () => {
		const form = formOf('audiobooks', book);
		expect(form.title).toBe('Lalka');
		expect(normalize('audiobooks', { ...form, description: '  ', year: '1891' as unknown as number, series_index: '2,5' as unknown as number })).toMatchObject({ description: null, year: 1891, series_index: 2.5 });
	});

	it('knows which fields changed', () => {
		const form = formOf('ebooks', book);
		expect(changedFields('ebooks', { ...form, title: 'Lalka ' }, form)).toEqual([]);
		expect(changedFields('ebooks', { ...form, genre: 'Powieść' }, form)).toEqual(['genre']);
	});

	it('says what is wrong, in the dictionary', () => {
		const form = formOf('audiobooks', book);
		expect(validate('audiobooks', form)).toBeNull();
		expect(validate('audiobooks', { ...form, title: ' ' })).toBe('book_edit.errors.title_required');
		expect(validate('audiobooks', { ...form, year: 99 })).toBe('book_edit.errors.year');
		expect(validate('audiobooks', { ...form, isbn: '978<x>' })).toBe('book_edit.errors.isbn');
		expect(validate('audiobooks', { ...form, isbn: 'B00ASIN123' })).toBeNull();
	});

	it('checks a cover file before it is sent', () => {
		expect(coverFileProblem({ type: 'image/png', size: 1000 })).toBeNull();
		expect(coverFileProblem({ type: 'image/gif', size: 1000 })).toBe('book_edit.errors.cover_type');
		expect(coverFileProblem({ type: 'image/jpeg', size: 11 * 1024 * 1024 })).toBe('book_edit.errors.cover_size');
	});

	it('reads and writes chapter times', () => {
		expect(parseClock('1:02:03')).toBe(3723);
		expect(parseClock('62:03')).toBe(3723);
		expect(parseClock('45,5')).toBe(45.5);
		expect(parseClock('1:x')).toBeNull();
		expect(formatClock(3723)).toBe('1:02:03');
		expect(formatClock(65)).toBe('1:05');
	});

	it('sorts chapters, starts the first at 0 and refuses bad ones', () => {
		expect(chaptersFrom([{ title: 'B', start: '2:00' }, { title: 'A', start: '0:01' }], 600)).toEqual([
			{ title: 'A', start_seconds: 0 },
			{ title: 'B', start_seconds: 120 }
		]);
		expect(chaptersFrom([], 600)).toBe('book_edit.errors.chapters_empty');
		expect(chaptersFrom([{ title: '', start: '0' }], 600)).toBe('book_edit.errors.chapter_title');
		expect(chaptersFrom([{ title: 'A', start: '20:00' }], 600)).toBe('book_edit.errors.chapter_start');
		expect(chaptersFrom([{ title: 'A', start: '0' }, { title: 'B', start: '0,5' }], 600)).toBe('book_edit.errors.chapters_close');
	});
});
