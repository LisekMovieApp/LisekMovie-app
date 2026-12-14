// Faza 38 — controls without a browser.
import { describe, expect, it } from 'vitest';
import { actionsFor, keymap, swipeDirection } from './input';

describe('controls', () => {
	it('maps keys to actions, custom keys win', () => {
		const map = keymap({ flap: ['KeyJ'] });
		expect(actionsFor('KeyJ', map)).toEqual(['flap']);
		expect(actionsFor('Space', map)).toEqual([]);
		expect(actionsFor('ArrowUp', map)).toEqual(['up']);
		expect(actionsFor('Escape', map)).toEqual(['pause']);
		expect(keymap({ flap: [] }).flap).toContain('Space');
	});
	it('turns swipes into directions', () => {
		expect(swipeDirection(3, 2)).toBeNull();
		expect(swipeDirection(80, 10)).toBe(1);
		expect(swipeDirection(-80, 10)).toBe(3);
		expect(swipeDirection(5, -60)).toBe(0);
		expect(swipeDirection(5, 60)).toBe(2);
	});
});
