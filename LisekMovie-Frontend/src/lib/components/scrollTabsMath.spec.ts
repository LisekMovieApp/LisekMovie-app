// Faza 36 — ScrollTabs' arrows step by items: targets, margins, edges,
// the remainder, and the animation (continuing, stopping, reduced motion).
import { describe, expect, it } from 'vitest';
import {
	MARGIN,
	ScrollAnimator,
	durationFor,
	easeInOutCubic,
	easeOutCubic,
	intoViewTarget,
	stepTarget,
	type Span
} from './scrollTabsMath';

/** Ten tabs of 100 px with 4 px gaps: 0–100, 104–204, … 936–1036. */
const tabs: Span[] = Array.from({ length: 10 }, (_, i) => ({ start: i * 104, end: i * 104 + 100 }));
const max = 1036 - 400;

const fullyVisible = (item: Span, scroll: number, width: number) =>
	item.start >= scroll - 0.5 && item.end <= scroll + width + 0.5;

describe('stepTarget', () => {
	it('brings the next cut-off tab (and the one after, when both fit) fully into view', () => {
		// 0–400 visible: tab 3 (312–412) is cut.
		const target = stepTarget(tabs, { scroll: 0, width: 400, max }, 1);
		expect(fullyVisible(tabs[3], target, 400)).toBe(true);
		expect(fullyVisible(tabs[4], target, 400)).toBe(true);
		// the left edge lands on a tab border (minus the margin)
		expect(tabs.some((t) => t.start - MARGIN === target)).toBe(true);
	});

	it('never stops with the revealed tab cut, and never overshoots the end', () => {
		for (let scroll = 0; scroll <= max; scroll += 37) {
			const target = stepTarget(tabs, { scroll, width: 400, max }, 1);
			expect(target).toBeGreaterThan(scroll);
			expect(target).toBeLessThanOrEqual(max);
			const revealed = tabs.find((t) => t.end > scroll + 400 + 1);
			if (revealed) expect(fullyVisible(revealed, target, 400)).toBe(true);
		}
	});

	it('near the end moves exactly what is left', () => {
		expect(stepTarget(tabs, { scroll: max - 30, width: 400, max }, 1)).toBe(max);
		expect(stepTarget(tabs, { scroll: max, width: 400, max }, 1)).toBe(max);
		expect(stepTarget(tabs, { scroll: 30, width: 400, max }, -1)).toBe(0);
		expect(stepTarget(tabs, { scroll: 0, width: 400, max }, -1)).toBe(0);
	});

	it('steps left the same way', () => {
		const scroll = 500;
		const target = stepTarget(tabs, { scroll, width: 400, max }, -1);
		expect(target).toBeLessThan(scroll);
		const revealed = [...tabs].reverse().find((t) => t.start < scroll - 1)!;
		expect(fullyVisible(revealed, target, 400)).toBe(true);
	});

	it('does nothing when everything fits', () => {
		expect(stepTarget(tabs.slice(0, 3), { scroll: 0, width: 400, max: 0 }, 1)).toBe(0);
	});

	it('handles a tab wider than the strip', () => {
		const wide: Span[] = [
			{ start: 0, end: 100 },
			{ start: 104, end: 704 },
			{ start: 708, end: 808 }
		];
		const target = stepTarget(wide, { scroll: 0, width: 400, max: 408 }, 1);
		expect(target).toBeGreaterThan(0);
		expect(target).toBeLessThanOrEqual(408);
	});
});

describe('intoViewTarget', () => {
	it('leaves a visible tab alone and brings a hidden one in with the margin', () => {
		expect(intoViewTarget(tabs[1], { scroll: 0, width: 400, max })).toBeNull();
		expect(intoViewTarget(tabs[6], { scroll: 0, width: 400, max })).toBe(
			tabs[6].end + MARGIN - 400
		);
		expect(intoViewTarget(tabs[2], { scroll: 300, width: 400, max })).toBe(tabs[2].start - MARGIN);
		expect(intoViewTarget(tabs[9], { scroll: 0, width: 400, max })).toBe(max);
		expect(intoViewTarget(tabs[0], { scroll: 300, width: 400, max })).toBe(0);
	});
});

describe('timing and easing', () => {
	it('takes 260–420 ms by distance', () => {
		expect(durationFor(0)).toBe(260);
		expect(durationFor(200)).toBe(310);
		expect(durationFor(5000)).toBe(420);
		expect(durationFor(-200)).toBe(310);
	});

	it('eases in and out, and out only when continuing', () => {
		expect(easeInOutCubic(0)).toBe(0);
		expect(easeInOutCubic(1)).toBe(1);
		expect(easeInOutCubic(0.5)).toBeCloseTo(0.5);
		expect(easeInOutCubic(0.1)).toBeLessThan(0.1); // gentle start
		expect(easeInOutCubic(0.9)).toBeGreaterThan(0.9); // gentle end
		expect(easeOutCubic(0.1)).toBeGreaterThan(0.1); // no second slow start
	});
});

describe('ScrollAnimator', () => {
	function clock() {
		let time = 0;
		const queue = new Map<number, (t: number) => void>();
		let id = 0;
		return {
			now: () => time,
			frame: (cb: (t: number) => void) => (queue.set(++id, cb), id),
			cancel: (handle: number) => void queue.delete(handle),
			advance(ms: number) {
				time += ms;
				const due = [...queue.entries()];
				queue.clear();
				for (const [, cb] of due) cb(time);
			},
			get pending() {
				return queue.size;
			}
		};
	}

	it('moves smoothly to the target and stops there', () => {
		const el = { scrollLeft: 0 };
		const c = clock();
		const a = new ScrollAnimator(el, c);
		a.to(300);
		expect(a.running).toBe(true);
		expect(a.target).toBe(300);
		c.advance(16);
		const early = el.scrollLeft;
		expect(early).toBeGreaterThan(0);
		expect(early).toBeLessThan(20); // gentle start, no jump
		for (let i = 0; i < 40; i++) c.advance(16);
		expect(el.scrollLeft).toBe(300);
		expect(a.running).toBe(false);
	});

	it('a new target while moving continues from where it is', () => {
		const el = { scrollLeft: 0 };
		const c = clock();
		const a = new ScrollAnimator(el, c);
		a.to(300);
		for (let i = 0; i < 6; i++) c.advance(16);
		const mid = el.scrollLeft;
		a.to(600);
		c.advance(16);
		expect(el.scrollLeft).toBeGreaterThan(mid); // keeps going, no step back
		for (let i = 0; i < 40; i++) c.advance(16);
		expect(el.scrollLeft).toBe(600);
	});

	it('stops at once when the user takes over', () => {
		const el = { scrollLeft: 0 };
		const c = clock();
		const a = new ScrollAnimator(el, c);
		a.to(300);
		c.advance(16);
		a.stop();
		const at = el.scrollLeft;
		c.advance(16);
		expect(el.scrollLeft).toBe(at);
		expect(c.pending).toBe(0);
		expect(a.target).toBeNull();
	});

	it('jumps with reduced motion', () => {
		const el = { scrollLeft: 0 };
		const c = clock();
		const a = new ScrollAnimator(el, c, () => true);
		a.to(250);
		expect(el.scrollLeft).toBe(250);
		expect(c.pending).toBe(0);
	});
});
