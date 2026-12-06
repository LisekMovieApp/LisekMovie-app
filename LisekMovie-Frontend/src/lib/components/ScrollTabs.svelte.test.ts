// Faza 29 — ScrollTabs: the arrows show only while there is more to that
// side, a click scrolls by part of the visible width, and they go away at
// the edges. jsdom has no layout, so the sizes are set by hand.
import { describe, expect, it, vi } from 'vitest';
import { createRawSnippet, flushSync } from 'svelte';
import { fireEvent, render, screen } from '@testing-library/svelte';
import ScrollTabs from './ScrollTabs.svelte';

const items = createRawSnippet(() => ({ render: () => '<a href="/a" aria-current="page">A</a>' }));

function sized(el: HTMLElement, client: number, scroll: number) {
	Object.defineProperty(el, 'clientWidth', { configurable: true, value: client });
	Object.defineProperty(el, 'scrollWidth', { configurable: true, value: scroll });
}

function strip(container: HTMLElement): HTMLElement {
	return container.querySelector('.scroll-tabs') as HTMLElement;
}

describe('ScrollTabs', () => {
	it('shows no arrows when everything fits', async () => {
		const { container } = render(ScrollTabs, { props: { children: items } });
		const el = strip(container);
		sized(el, 500, 500);
		await fireEvent.scroll(el);
		expect(screen.queryByTestId('scroll-left')).toBeNull();
		expect(screen.queryByTestId('scroll-right')).toBeNull();
	});

	it('Faza 36: the arrows keep their place and fade at the edges; a click glides to the next stop', async () => {
		const frames: FrameRequestCallback[] = [];
		const raf = vi
			.spyOn(globalThis, 'requestAnimationFrame')
			.mockImplementation((cb) => (frames.push(cb), frames.length));
		try {
			const { container } = render(ScrollTabs, { props: { children: items } });
			const el = strip(container);
			sized(el, 400, 1200);
			el.scrollLeft = 0;
			await fireEvent.scroll(el);
			const left = screen.getByTestId('scroll-left');
			const right = screen.getByTestId('scroll-right');
			// at the start the left arrow is there (no layout jump) but hidden and inert
			expect(left.getAttribute('aria-hidden')).toBe('true');
			expect((left as HTMLButtonElement).disabled).toBe(true);
			expect(left.className).toContain('opacity-0');
			expect(right.getAttribute('aria-hidden')).toBe('false');
			expect(right.getAttribute('aria-label')).toMatch(/prawo|right/);

			await fireEvent.click(right);
			// our own animation, not the browser's smooth scroll
			expect(frames.length).toBeGreaterThan(0);
			let now = performance.now();
			for (let i = 0; i < 60 && frames.length; i++) {
				now += 16;
				frames.splice(0).forEach((cb) => cb(now));
			}
			// no items with a size in jsdom: the step goes to the end, not past it
			expect(el.scrollLeft).toBe(800);
			await fireEvent.scroll(el);
			flushSync();
			expect(screen.getByTestId('scroll-right').getAttribute('aria-hidden')).toBe('true');
			expect(screen.getByTestId('scroll-left').getAttribute('aria-hidden')).toBe('false');
		} finally {
			raf.mockRestore();
		}
	});

	it('Faza 36: a wheel stops the animation at once', async () => {
		const frames: FrameRequestCallback[] = [];
		const raf = vi
			.spyOn(globalThis, 'requestAnimationFrame')
			.mockImplementation((cb) => (frames.push(cb), frames.length));
		const caf = vi.spyOn(globalThis, 'cancelAnimationFrame').mockImplementation(() => {});
		try {
			const { container } = render(ScrollTabs, { props: { children: items } });
			const el = strip(container);
			sized(el, 400, 1200);
			el.scrollLeft = 0;
			await fireEvent.scroll(el);
			await fireEvent.click(screen.getByTestId('scroll-right'));
			expect(frames.length).toBe(1);
			await fireEvent.wheel(el);
			expect(caf).toHaveBeenCalled();
		} finally {
			raf.mockRestore();
			caf.mockRestore();
		}
	});

	it('a resize is measured in the next frame, not inside the observer (Faza 32)', async () => {
		// Changing the arrows inside the ResizeObserver callback resized the
		// strip again: "ResizeObserver loop completed with undelivered notifications".
		let notify: () => void = () => {};
		const RealObserver = globalThis.ResizeObserver;
		globalThis.ResizeObserver = class {
			constructor(cb: () => void) {
				notify = cb;
			}
			observe() {}
			disconnect() {}
		} as unknown as typeof ResizeObserver;
		const frames: FrameRequestCallback[] = [];
		const raf = vi
			.spyOn(globalThis, 'requestAnimationFrame')
			.mockImplementation((cb) => (frames.push(cb), frames.length));
		try {
			const { container } = render(ScrollTabs, { props: { children: items } });
			const el = strip(container);
			sized(el, 400, 1200);
			notify();
			notify();
			flushSync();
			expect(screen.queryByTestId('scroll-right')).toBeNull();
			expect(frames).toHaveLength(1);
			frames[0](0);
			flushSync();
			expect(screen.getByTestId('scroll-right')).toBeTruthy();
		} finally {
			raf.mockRestore();
			globalThis.ResizeObserver = RealObserver;
		}
	});
});
