/**
 * Faza 38 — controls: keys by `KeyboardEvent.code` (remappable in the
 * settings), pointer and touch (big zones, swipes), and gamepads
 * (Gamepad API, polled once per frame).
 */
export type Action = 'flap' | 'up' | 'down' | 'left' | 'right' | 'pause' | 'mute' | 'fullscreen';

export const DEFAULT_KEYS: Record<Action, string[]> = {
	flap: ['Space', 'ArrowUp', 'KeyW', 'Enter'],
	up: ['ArrowUp', 'KeyW'],
	down: ['ArrowDown', 'KeyS'],
	left: ['ArrowLeft', 'KeyA'],
	right: ['ArrowRight', 'KeyD'],
	pause: ['Escape', 'KeyP'],
	mute: ['KeyM'],
	fullscreen: ['KeyF']
};

export const ACTIONS = Object.keys(DEFAULT_KEYS) as Action[];

/** The player's keys over the defaults (an action with no keys keeps its defaults). */
export function keymap(custom: Record<string, string[]> | undefined): Record<Action, string[]> {
	const out = { ...DEFAULT_KEYS };
	for (const a of ACTIONS) {
		const keys = custom?.[a];
		if (keys && keys.length) out[a] = keys;
	}
	return out;
}

const BY_KEYCODE: Record<number, string> = {
	37: 'ArrowLeft',
	38: 'ArrowUp',
	39: 'ArrowRight',
	40: 'ArrowDown',
	13: 'Enter',
	32: 'Space',
	27: 'Escape'
};
const BY_KEY: Record<string, string> = {
	Left: 'ArrowLeft',
	Up: 'ArrowUp',
	Right: 'ArrowRight',
	Down: 'ArrowDown',
	Enter: 'Enter',
	' ': 'Space',
	Escape: 'Escape',
	Esc: 'Escape'
};

/**
 * Faza 39: the key's `code`, or what a TV remote means when its browser
 * sends no `code` (D-pad and OK as `key` or `keyCode` only).
 */
export function codeOf(e: Pick<KeyboardEvent, 'code' | 'key' | 'keyCode'>): string {
	if (e.code && e.code !== 'Unidentified') return e.code;
	return BY_KEY[e.key] ?? BY_KEYCODE[e.keyCode] ?? '';
}

/** Actions a key triggers (one key may do several: ArrowUp flaps and steers). */
export function actionsFor(code: string, map: Record<Action, string[]>): Action[] {
	return ACTIONS.filter((a) => map[a].includes(code));
}

/** A swipe's direction (0 up, 1 right, 2 down, 3 left) or `null` for a tap. */
export function swipeDirection(dx: number, dy: number, min = 24): number | null {
	if (Math.abs(dx) < min && Math.abs(dy) < min) return null;
	if (Math.abs(dx) > Math.abs(dy)) return dx > 0 ? 1 : 3;
	return dy > 0 ? 2 : 0;
}

/** Edge-detected gamepad buttons and the left stick / d-pad direction. */
export class GamepadReader {
	#prev = new Set<number>();
	#dir = -1;
	/** Polls the first connected pad; calls `onAction` for new presses. */
	poll(onAction: (a: Action) => void, onDir: (dir: number) => void): void {
		if (typeof navigator === 'undefined' || !navigator.getGamepads) return;
		const pad = navigator.getGamepads().find((p) => p && p.connected);
		if (!pad) return;
		const pressed = new Set<number>();
		pad.buttons.forEach((b, i) => {
			if (b.pressed) pressed.add(i);
		});
		const fresh = (i: number) => pressed.has(i) && !this.#prev.has(i);
		if (fresh(0) || fresh(1)) onAction('flap');
		if (fresh(9)) onAction('pause');
		const [x = 0, y = 0] = pad.axes;
		let dir = -1;
		if (pressed.has(12) || y < -0.6) dir = 0;
		else if (pressed.has(15) || x > 0.6) dir = 1;
		else if (pressed.has(13) || y > 0.6) dir = 2;
		else if (pressed.has(14) || x < -0.6) dir = 3;
		if (dir !== -1 && dir !== this.#dir) onDir(dir);
		this.#dir = dir;
		this.#prev = pressed;
	}
}

/** Typing in a form field must not steer the game. */
export function isTyping(target: EventTarget | null): boolean {
	const el = target as HTMLElement | null;
	return (
		!!el &&
		(el.tagName === 'INPUT' ||
			el.tagName === 'TEXTAREA' ||
			el.tagName === 'SELECT' ||
			el.isContentEditable)
	);
}
