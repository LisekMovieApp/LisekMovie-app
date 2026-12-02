/**
 * Faza 32 — runs `fn` once in the next animation frame however often it is
 * asked for in between. A ResizeObserver callback that changes the layout
 * right away (arrows of ScrollTabs appearing, a carousel's offset) makes
 * the browser report "ResizeObserver loop completed with undelivered
 * notifications"; measuring in the next frame breaks that loop.
 */
export function frameThrottle(fn: () => void): { schedule: () => void; cancel: () => void } {
	let id: number | null = null;
	const raf = typeof requestAnimationFrame === 'function' ? requestAnimationFrame : (cb: FrameRequestCallback) => setTimeout(() => cb(0), 16) as unknown as number;
	const caf = typeof cancelAnimationFrame === 'function' ? cancelAnimationFrame : (handle: number) => clearTimeout(handle);
	return {
		schedule() {
			if (id !== null) return;
			id = raf(() => {
				id = null;
				fn();
			});
		},
		cancel() {
			if (id !== null) caf(id);
			id = null;
		}
	};
}
