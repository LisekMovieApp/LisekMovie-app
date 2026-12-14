import { describe, expect, it } from 'vitest';
import { secondsLeft, shareText } from './share';

describe('Lisie Oko summary', () => {
	it('has no titles and no emoji', () => {
		const text = shareText({
			mode: 'daily',
			date: '14.12.2026',
			correct: 2,
			total: 3,
			score: 450,
			results: [true, false, true],
			label: 'Lisie Oko',
			points: 'pkt'
		});
		expect(text).toBe('Lisie Oko 14.12.2026 · 2/3 · 450 pkt\n[X - X]');
		expect(text).not.toMatch(/[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{25A0}-\u{25FF}]/u);
	});
	it('training has no date', () => {
		expect(
			shareText({
				mode: 'training',
				date: 'x',
				correct: 0,
				total: 1,
				score: 0,
				results: [false],
				label: 'L',
				points: 'p'
			})
		).toBe('L · 0/1 · 0 p\n[-]');
	});
	it('counts down', () => {
		expect(secondsLeft(30, 1000, 1000)).toBe(30);
		expect(secondsLeft(30, 1000, 11500)).toBe(20);
		expect(secondsLeft(30, 0, 99000)).toBe(0);
	});
});
