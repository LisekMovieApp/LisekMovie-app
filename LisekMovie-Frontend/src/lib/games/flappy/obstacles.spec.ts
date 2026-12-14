// Faza 39 — the obstacles' art: the same seed draws the same obstacle, the
// family follows the theme and the level, and the art's body always
// covers the simulation's hitbox (irregular bits only stick out of it).
import { describe, expect, it } from 'vitest';
import { BODY_LEFT, BODY_RIGHT, CAP_OUT, familyFor, seeded, variantSeed, W } from './obstacles';
import { FP, OBSTACLE_WIDTH } from './sim';

describe('Flappy Fox obstacle art', () => {
	it('covers the hitbox (and only reaches out of it)', () => {
		expect(W).toBe(OBSTACLE_WIDTH / FP);
		expect(BODY_LEFT).toBeLessThanOrEqual(0);
		expect(BODY_RIGHT).toBeGreaterThanOrEqual(W);
		expect(CAP_OUT).toBeLessThanOrEqual(16);
	});

	it('is deterministic for a seed', () => {
		const a = seeded(variantSeed('forest', 3));
		const b = seeded(variantSeed('forest', 3));
		const xs = Array.from({ length: 50 }, () => a());
		expect(Array.from({ length: 50 }, () => b())).toEqual(xs);
		expect(xs.every((x) => x >= 0 && x < 1)).toBe(true);
		expect(variantSeed('forest', 7)).toBe(variantSeed('forest', 3));
		expect(variantSeed('cave', 1)).not.toBe(variantSeed('forest', 1));
	});

	it('picks the family from the theme and the level', () => {
		expect(familyFor('las', false, false, 3)).toBe('forest');
		expect(familyFor('noc', false, false, 0)).toBe('festival');
		expect(familyFor('zima', false, false, 0)).toBe('winter');
		expect(familyFor('zlota_jesien', false, false, 0)).toBe('autumn');
		expect(familyFor('las', true, false, 3)).toBe('cave');
		expect(familyFor('las', true, false, 2)).toBe('forest');
		expect(familyFor('las', true, true, 2)).toBe('cave');
		expect(familyFor('nieznany', false, false, 1)).toBe('forest');
	});
});
