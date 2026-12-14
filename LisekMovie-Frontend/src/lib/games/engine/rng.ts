/**
 * Faza 38 — `mulberry32`, bit for bit the generator of the server
 * (`lisek-games/src/rng.rs`): the simulations must agree exactly.
 */
export class Rng {
	#s: number;
	constructor(seed: number) {
		this.#s = seed >>> 0;
	}
	nextU32(): number {
		this.#s = (this.#s + 0x6d2b79f5) >>> 0;
		let t = this.#s;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return (t ^ (t >>> 14)) >>> 0;
	}
	below(n: number): number {
		return n <= 0 ? 0 : this.nextU32() % n;
	}
	range(lo: number, hi: number): number {
		return hi <= lo ? lo : lo + this.below(hi - lo + 1);
	}
	chance(percent: number): boolean {
		return this.below(100) < percent;
	}
}

/** Integer division like Rust's `/` on i64 (towards zero). */
export const div = (a: number, b: number): number => Math.trunc(a / b);

/** Rust's `rem_euclid`. */
export const remEuclid = (a: number, b: number): number => ((a % b) + b) % b;

/** Integer triangle wave (see `rng.rs::triangle`). */
export function triangle(t: number, period: number, amp: number): number {
	if (period <= 0 || amp === 0) return 0;
	const p = remEuclid(t, period);
	const q = div(period, 4);
	if (q === 0) return 0;
	if (p < q) return div(amp * p, q);
	if (p < 3 * q) return amp - div(amp * (p - q), q);
	return -amp + div(amp * (p - 3 * q), Math.max(q, 1));
}
