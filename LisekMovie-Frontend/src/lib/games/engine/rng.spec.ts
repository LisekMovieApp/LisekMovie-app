// Faza 38 — the generator and integer helpers must match the server.
import { describe, expect, it } from 'vitest';
import { Rng, div, remEuclid, triangle } from './rng';

describe('mulberry32', () => {
	it('gives the numbers of lisek-games/src/rng.rs', () => {
		const r = new Rng(42);
		expect([r.nextU32(), r.nextU32(), r.nextU32(), r.nextU32()]).toEqual([
			2581720956, 1925393290, 3661312704, 2876485805
		]);
	});
	it('divides and wraps like Rust', () => {
		expect(div(-7, 2)).toBe(-3);
		expect(remEuclid(-1, 20)).toBe(19);
		expect([0, 25, 50, 75, 100].map((t) => triangle(t, 100, 40))).toEqual([0, 40, 0, -40, 0]);
	});
});
