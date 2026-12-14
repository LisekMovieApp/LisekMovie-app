// Faza 39 — keys that belong to a game: arrows, Space, PageUp/PageDown,
// Home/End (repeats included) while it is on; never text fields; TV
// remotes without `code`, media keys and the Back key.
import { describe, expect, it } from 'vitest';
import { gameOwnsKey, isBack, isMediaPause, SCROLL_KEYS } from './guard';
import { codeOf } from './input';

const ev = (code: string, target: EventTarget | null = null, key = '', keyCode = 0) => ({
	code,
	key,
	keyCode,
	target
});

describe('game key guard', () => {
	it('owns every key a browser scrolls with', () => {
		for (const k of [
			'ArrowUp',
			'ArrowDown',
			'ArrowLeft',
			'ArrowRight',
			'Space',
			'PageUp',
			'PageDown',
			'Home',
			'End'
		]) {
			expect(SCROLL_KEYS.has(k)).toBe(true);
			expect(gameOwnsKey(ev(k), false)).toBe(true);
		}
		expect(gameOwnsKey(ev('KeyM'), true)).toBe(true);
		expect(gameOwnsKey(ev('KeyQ'), false)).toBe(false);
	});

	it('leaves text fields alone', () => {
		const input = { tagName: 'INPUT', isContentEditable: false } as unknown as EventTarget;
		expect(gameOwnsKey(ev('ArrowDown', input), true)).toBe(false);
	});

	it('understands TV remotes', () => {
		expect(gameOwnsKey(ev('', null, '', 40), false)).toBe(true);
		expect(codeOf({ code: '', key: 'Down', keyCode: 0 })).toBe('ArrowDown');
		expect(codeOf({ code: 'Unidentified', key: '', keyCode: 13 })).toBe('Enter');
		expect(codeOf({ code: 'KeyW', key: 'w', keyCode: 87 })).toBe('KeyW');
		expect(isMediaPause({ key: 'MediaPlayPause', keyCode: 0 })).toBe(true);
		expect(isMediaPause({ key: '', keyCode: 415 })).toBe(true);
		expect(isBack({ key: 'GoBack', keyCode: 0 })).toBe(true);
		expect(isBack({ key: '', keyCode: 10009 })).toBe(true);
		expect(isBack({ key: 'Escape', keyCode: 27 })).toBe(false);
	});
});
