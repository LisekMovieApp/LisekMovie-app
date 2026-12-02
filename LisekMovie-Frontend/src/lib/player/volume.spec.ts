// Faza 31 — the shared volume model of the film and live TV players.
import { describe, it, expect } from 'vitest';
import {
	applyVolume,
	clampVolume,
	setLevel,
	stepVolume,
	toggleMuted,
	volumeIconOf,
	wheelDelta
} from './volume';

describe('volume model', () => {
	it('clamps and rounds', () => {
		expect(clampVolume(1.4)).toBe(1);
		expect(clampVolume(-1)).toBe(0);
		expect(clampVolume(0.333)).toBe(0.33);
		expect(clampVolume(Number.NaN)).toBe(1);
	});

	it('a slider level of 0 mutes, anything else unmutes', () => {
		expect(setLevel(0)).toEqual({ volume: 0, muted: true });
		expect(setLevel(0.3)).toEqual({ volume: 0.3, muted: false });
	});

	it('steps from what is heard', () => {
		expect(stepVolume({ volume: 0.5, muted: false }, 0.1)).toEqual({ volume: 0.6, muted: false });
		expect(stepVolume({ volume: 0.8, muted: true }, 0.1)).toEqual({ volume: 0.1, muted: false });
		expect(stepVolume({ volume: 0.05, muted: false }, -0.1)).toEqual({ volume: 0, muted: true });
	});

	it('unmutes to the last level, or half when it was 0', () => {
		expect(toggleMuted({ volume: 0.7, muted: false })).toEqual({ volume: 0.7, muted: true });
		expect(toggleMuted({ volume: 0.7, muted: true })).toEqual({ volume: 0.7, muted: false });
		expect(toggleMuted({ volume: 0, muted: true })).toEqual({ volume: 0.5, muted: false });
	});

	it('writes only what changed onto the element', () => {
		const writes: string[] = [];
		let level = 1;
		let silent = false;
		const element = {
			get volume() {
				return level;
			},
			set volume(value: number) {
				writes.push('volume');
				level = value;
			},
			get muted() {
				return silent;
			},
			set muted(value: boolean) {
				writes.push('muted');
				silent = value;
			}
		} as unknown as HTMLMediaElement;
		applyVolume(element, { volume: 1, muted: true });
		expect(writes).toEqual(['muted']);
	});

	it('wheel up is louder, sideways is ignored', () => {
		expect(wheelDelta({ deltaY: -100, deltaX: 0 })).toBeGreaterThan(0);
		expect(wheelDelta({ deltaY: 100, deltaX: 0 })).toBeLessThan(0);
		expect(wheelDelta({ deltaY: 10, deltaX: 50 })).toBe(0);
	});

	it('icons follow the level', () => {
		expect(volumeIconOf({ volume: 0.2, muted: false })).toBe('volume_low');
		expect(volumeIconOf({ volume: 0.9, muted: true })).toBe('muted');
		expect(volumeIconOf({ volume: 0.9, muted: false })).toBe('volume');
	});
});
