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

	it('shows the arrow towards the hidden side and scrolls by most of the width', async () => {
		const { container } = render(ScrollTabs, { props: { children: items } });
		const el = strip(container);
		sized(el, 400, 1200);
		const scrollBy = vi.fn((options: ScrollToOptions) => {
			el.scrollLeft += options.left ?? 0;
		});
		el.scrollBy = scrollBy as unknown as HTMLElement['scrollBy'];
		el.scrollLeft = 0;
		await fireEvent.scroll(el);
		expect(screen.queryByTestId('scroll-left')).toBeNull();
		const right = screen.getByTestId('scroll-right');
		expect(right.getAttribute('aria-label')).toMatch(/prawo|right/);

		await fireEvent.click(right);
		expect(scrollBy).toHaveBeenCalledWith({ left: 400 * 0.65, behavior: 'smooth' });
		await fireEvent.scroll(el);
		expect(screen.getByTestId('scroll-left')).toBeTruthy();
		expect(screen.getByTestId('scroll-right')).toBeTruthy();

		// At the right edge only the left arrow is left.
		el.scrollLeft = 800;
		await fireEvent.scroll(el);
		flushSync();
		expect(screen.queryByTestId('scroll-right')).toBeNull();
		expect(screen.getByTestId('scroll-left')).toBeTruthy();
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
		const raf = vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((cb) => (frames.push(cb), frames.length));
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
