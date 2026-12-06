/**
 * Faza 36 — where ScrollTabs' arrows scroll to, and how fast. Pure
 * functions, so they are tested without a browser.
 *
 * The arrows step by items, not by a share of the width: the first item
 * cut off (or hidden) on that side — and the next one, when both fit —
 * becomes fully visible with a small margin, and the opposite edge lands
 * on an item's border when that keeps the target in view. Near the end
 * the strip moves exactly as far as is left.
 */

/** An item's horizontal extent in the strip's content (px from its start). */
export interface Span {
	start: number;
	end: number;
}

export interface Viewport {
	/** Current `scrollLeft`. */
	scroll: number;
	/** Visible width (`clientWidth`). */
	width: number;
	/** Largest `scrollLeft` (`scrollWidth - clientWidth`). */
	max: number;
}

/** Space kept beside an item brought into view. */
export const MARGIN = 12;

const EPSILON = 1;

function clamp(value: number, min: number, max: number): number {
	return Math.min(Math.max(value, min), max);
}

/**
 * The scroll position after one arrow click towards `direction`
 * (-1: left, 1: right). Never past the ends; a remainder smaller than
 * two margins is taken whole, so no thin sliver is left over.
 */
export function stepTarget(
	items: Span[],
	view: Viewport,
	direction: -1 | 1,
	margin = MARGIN
): number {
	const { scroll, width, max } = view;
	if (max <= 0) return 0;
	const sorted = [...items].sort((a, b) => a.start - b.start);
	let target: number;
	if (direction === 1) {
		const right = scroll + width;
		const index = sorted.findIndex((item) => item.end > right + EPSILON);
		if (index === -1) return max;
		const item = sorted[index];
		const next = sorted[index + 1];
		let want = item.end + margin - width;
		if (next && next.end - item.start + 2 * margin <= width) want = next.end + margin - width;
		// The left edge on an item border, if the item stays fully in view.
		const border = sorted.find(
			(s) => s.start - margin >= want - EPSILON && s.start - margin <= item.start - margin + EPSILON
		);
		target = border ? Math.max(want, border.start - margin) : want;
		target = Math.max(target, scroll + 1);
		if (max - target < 2 * margin) target = max;
	} else {
		const index = sorted.findLastIndex((item) => item.start < scroll - EPSILON);
		if (index === -1) return 0;
		const item = sorted[index];
		const previous = sorted[index - 1];
		let want = item.start - margin;
		if (previous && item.end - previous.start + 2 * margin <= width) want = previous.start - margin;
		// The right edge on an item border, if the item stays fully in view.
		const border = [...sorted]
			.reverse()
			.find(
				(s) =>
					s.end + margin <= want + width + EPSILON &&
					s.end + margin - width >= item.end + margin - width - EPSILON
			);
		target = border ? Math.min(want, border.end + margin - width) : want;
		target = Math.min(target, scroll - 1);
		if (target < 2 * margin) target = 0;
	}
	return clamp(Math.round(target), 0, max);
}

/** Where to scroll so `item` is fully visible, or null when it already is. */
export function intoViewTarget(item: Span, view: Viewport, margin = MARGIN): number | null {
	const { scroll, width, max } = view;
	if (item.start >= scroll - EPSILON && item.end <= scroll + width + EPSILON) return null;
	const target = item.start < scroll ? item.start - margin : item.end + margin - width;
	const clamped = clamp(
		Math.round(target < 2 * margin ? 0 : max - target < 2 * margin ? max : target),
		0,
		Math.max(0, max)
	);
	return clamped === Math.round(scroll) ? null : clamped;
}

/** Animation length for a distance: 260–420 ms, longer for longer trips. */
export function durationFor(distance: number): number {
	return clamp(260 + Math.abs(distance) * 0.25, 260, 420);
}

/** Gentle start and end. */
export function easeInOutCubic(t: number): number {
	const x = clamp(t, 0, 1);
	return x < 0.5 ? 4 * x * x * x : 1 - (-2 * x + 2) ** 3 / 2;
}

/** For a trip that continues an earlier one: no slow start again. */
export function easeOutCubic(t: number): number {
	const x = clamp(t, 0, 1);
	return 1 - (1 - x) ** 3;
}

export interface Clock {
	now: () => number;
	frame: (cb: (time: number) => void) => number;
	cancel: (id: number) => void;
}

/**
 * Animates an element's `scrollLeft` with requestAnimationFrame. A new
 * target while moving continues from where the strip is (eased out, no
 * second slow start); `stop()` (wheel, touch, drag) ends it at once;
 * `reduced` jumps straight to the target.
 */
export class ScrollAnimator {
	#id: number | null = null;
	#target: number | null = null;
	#el: { scrollLeft: number };
	#clock: Clock;
	#reduced: () => boolean;

	constructor(el: { scrollLeft: number }, clock: Clock, reduced: () => boolean = () => false) {
		this.#el = el;
		this.#clock = clock;
		this.#reduced = reduced;
	}

	get running(): boolean {
		return this.#id !== null;
	}

	/** Where the current trip ends (the next arrow click starts from there). */
	get target(): number | null {
		return this.#target;
	}

	to(target: number): void {
		const continuing = this.running;
		this.stop();
		const from = this.#el.scrollLeft;
		if (this.#reduced() || Math.abs(target - from) < 1) {
			this.#el.scrollLeft = target;
			return;
		}
		this.#target = target;
		const duration = durationFor(target - from);
		const ease = continuing ? easeOutCubic : easeInOutCubic;
		const start = this.#clock.now();
		const tick = (time: number) => {
			const t = Math.min(1, (time - start) / duration);
			this.#el.scrollLeft = from + (target - from) * ease(t);
			if (t < 1) this.#id = this.#clock.frame(tick);
			else {
				this.#id = null;
				this.#target = null;
			}
		};
		this.#id = this.#clock.frame(tick);
	}

	stop(): void {
		if (this.#id !== null) this.#clock.cancel(this.#id);
		this.#id = null;
		this.#target = null;
	}
}
