import { describe, expect, it } from 'vitest';
import { IMAGE_STEPS, sized, withVersion, withWidth } from './api';

describe('picture copies (Faza 41)', () => {
	it('asks for the smallest step at least as wide', () => {
		expect(withWidth('/api/media/1/poster', 152)).toBe('/api/media/1/poster?w=342');
		expect(withWidth('/api/media/1/poster', 342)).toBe('/api/media/1/poster?w=342');
		expect(withWidth('/api/media/1/poster', 343)).toBe('/api/media/1/poster?w=500');
		expect(withWidth('/api/users/1/avatar?v=2', 100)).toBe('/api/users/1/avatar?v=2&w=342');
		expect(withWidth('/api/media/1/backdrop', 1920)).toBe('/api/media/1/backdrop');
		expect(withWidth('', 100)).toBe('');
	});

	it('lists copies up to three times the shown width', () => {
		const s = sized('/api/media/1/poster', 152);
		expect(s.src).toBe('/api/media/1/poster?w=342');
		expect(s.srcset).toBe('/api/media/1/poster?w=342 342w, /api/media/1/poster?w=500 500w');
		expect(s.sizes).toBe('152px');
		const big = sized('/api/media/1/thumb', 720, '100vw');
		expect(big.srcset?.split(', ')).toHaveLength(IMAGE_STEPS.length);
		expect(big.sizes).toBe('100vw');
	});

	it('adds a reload counter with the right separator', () => {
		expect(withVersion('/api/audiobooks/books/1/cover', 0)).toBe('/api/audiobooks/books/1/cover');
		expect(withVersion('/api/audiobooks/books/1/cover', 7)).toBe(
			'/api/audiobooks/books/1/cover?v=7'
		);
		expect(withVersion('/a?w=342', 7)).toBe('/a?w=342&v=7');
	});
});
