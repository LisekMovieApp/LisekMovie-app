/**
 * Faza 39 — while a game is on (playing, paused, starting) its keys and
 * gestures belong to the game: arrows, Space, PageUp/PageDown, Home/End
 * (held keys repeat too), the wheel and touch moves must not scroll the
 * page, and the arrows must not reach the app's spatial navigation (Faza
 * 36), which would move the focus onto the toolbar buttons. Off the game
 * (menus, results, text fields) nothing is touched.
 *
 * Listeners sit on `window` in the capture phase with `passive: false`, so
 * they run before the spatial navigation and may cancel scrolling.
 */
import { isTyping } from './input';

/** Keys a browser scrolls with (by `KeyboardEvent.code`). */
export const SCROLL_KEYS = new Set([
	'ArrowUp',
	'ArrowDown',
	'ArrowLeft',
	'ArrowRight',
	'Space',
	'PageUp',
	'PageDown',
	'Home',
	'End'
]);

/** D-pad codes some TV browsers send without a `code` (keyCode). */
const DPAD_KEYCODES = new Set([37, 38, 39, 40, 13]);

/** Media keys of a keyboard or remote that mean "pause / resume". */
export function isMediaPause(e: Pick<KeyboardEvent, 'key' | 'keyCode'>): boolean {
	return (
		e.key === 'MediaPlayPause' ||
		e.key === 'MediaPause' ||
		e.key === 'MediaPlay' ||
		e.keyCode === 179 || // MediaPlayPause (Windows / Chromium)
		e.keyCode === 415 || // Play (webOS, Tizen)
		e.keyCode === 19 // Pause (webOS, Tizen)
	);
}

/** The remote's Back key (Android TV `GoBack`/`BrowserBack`, Tizen 10009, webOS 461). */
export function isBack(e: Pick<KeyboardEvent, 'key' | 'keyCode'>): boolean {
	return e.key === 'GoBack' || e.key === 'BrowserBack' || e.keyCode === 10009 || e.keyCode === 461;
}

/** Whether the page must not see this key while a game is on. */
export function gameOwnsKey(
	e: Pick<KeyboardEvent, 'code' | 'key' | 'keyCode' | 'target'>,
	gameKey: boolean
): boolean {
	if (isTyping(e.target)) return false;
	return gameKey || SCROLL_KEYS.has(e.code) || (!e.code && DPAD_KEYCODES.has(e.keyCode));
}

export interface GuardOptions {
	/** The game is on (keys, wheel and touch belong to it). */
	active: () => boolean;
	/** Each key while the game is on screen (the stage decides what it does). */
	onKey: (e: KeyboardEvent) => void;
	/** The remote's Back key or the app's `spatialback` while a game is on. */
	onBack: () => void;
}

/** Installs the guard; returns the uninstaller. */
export function guardGame(o: GuardOptions): () => void {
	const key = (e: KeyboardEvent) => o.onKey(e);
	const block = (e: Event) => {
		if (o.active() && e.cancelable) e.preventDefault();
	};
	const back = (e: Event) => {
		if (!o.active()) return;
		e.preventDefault();
		o.onBack();
	};
	window.addEventListener('keydown', key, { capture: true, passive: false });
	window.addEventListener('wheel', block, { capture: true, passive: false });
	window.addEventListener('touchmove', block, { capture: true, passive: false });
	window.addEventListener('spatialback', back);
	// iOS Safari pinch-zoom (it ignores touch-action on the page).
	window.addEventListener('gesturestart', block, { passive: false });
	return () => {
		window.removeEventListener('gesturestart', block);
		document.documentElement.classList.remove('game-on');
		window.removeEventListener('keydown', key, { capture: true });
		window.removeEventListener('wheel', block, { capture: true });
		window.removeEventListener('touchmove', block, { capture: true });
		window.removeEventListener('spatialback', back);
	};
}
