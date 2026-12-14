/**
 * Faza 38 — a sharp canvas on any screen: the backing store follows the
 * element's CSS size times `devicePixelRatio` (capped at 3), and the game
 * draws in its own world units scaled to fit.
 */
export interface Fit {
	/** Device pixels per world unit. */
	scale: number;
	/** CSS size of the canvas. */
	width: number;
	height: number;
	dpr: number;
}

export function fitCanvas(canvas: HTMLCanvasElement): Fit {
	const rect = canvas.getBoundingClientRect();
	const dpr = Math.min(Math.max(window.devicePixelRatio || 1, 1), 3);
	const w = Math.max(1, Math.round(rect.width * dpr));
	const h = Math.max(1, Math.round(rect.height * dpr));
	if (canvas.width !== w || canvas.height !== h) {
		canvas.width = w;
		canvas.height = h;
	}
	return { scale: 1, width: rect.width, height: rect.height, dpr };
}

/** Watches the canvas' size; returns the cleanup. */
export function watchSize(canvas: HTMLCanvasElement, onResize: () => void): () => void {
	if (typeof ResizeObserver === 'undefined') {
		window.addEventListener('resize', onResize);
		return () => window.removeEventListener('resize', onResize);
	}
	const ro = new ResizeObserver(() => onResize());
	ro.observe(canvas);
	return () => ro.disconnect();
}

/** Linear interpolation (the renderer between two steps). */
export const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;

/** Whether the system asks for less motion. */
export function prefersReducedMotion(): boolean {
	try {
		return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
	} catch {
		return false;
	}
}
