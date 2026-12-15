// Faza 40 — the engine honours `muted` from its first moment: muted before
// the context exists gives a master gain of 0 when it is made; unmuting and
// muting again reach the gain at once; muted effects are not even built.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { GameAudio } from './audio';

class FakeParam {
	value = 1;
	setTargetAtTime(v: number) {
		this.value = v;
	}
	setValueAtTime(v: number) {
		this.value = v;
	}
	cancelScheduledValues() {}
	exponentialRampToValueAtTime() {}
}
class FakeNode {
	gain = new FakeParam();
	frequency = new FakeParam();
	type = '';
	connect(n: unknown) {
		return n;
	}
	start() {}
	stop() {}
}
let oscillators = 0;
class FakeContext {
	static made = 0;
	currentTime = 0;
	sampleRate = 8000;
	state = 'running';
	destination = new FakeNode();
	constructor() {
		FakeContext.made++;
	}
	createGain() {
		return new FakeNode();
	}
	createDynamicsCompressor() {
		return new FakeNode();
	}
	createOscillator() {
		oscillators++;
		return new FakeNode();
	}
	createBuffer() {
		return { getChannelData: () => new Float32Array(8) };
	}
	resume() {
		return Promise.resolve();
	}
	close() {
		return Promise.resolve();
	}
}

afterEach(() => vi.unstubAllGlobals());

describe('GameAudio and mute', () => {
	it('is born silent when muted before the context exists', () => {
		vi.stubGlobal('window', { AudioContext: FakeContext });
		const a = new GameAudio();
		a.setVolumes({ master: 0.8, music: 0.6, sfx: 0.8, muted: true });
		expect(a.masterGain).toBeNull();
		a.unlock();
		expect(a.masterGain).toBe(0);
	});

	it('follows mute and unmute at once', () => {
		vi.stubGlobal('window', { AudioContext: FakeContext });
		const a = new GameAudio();
		a.unlock();
		expect(a.masterGain).toBe(0.8);
		a.setVolumes({ master: 0.5, music: 0.6, sfx: 0.8, muted: true });
		expect(a.masterGain).toBe(0);
		a.setVolumes({ master: 0.5, music: 0.6, sfx: 0.8, muted: false });
		expect(a.masterGain).toBe(0.5);
	});

	it('builds no sound while muted', () => {
		vi.stubGlobal('window', { AudioContext: FakeContext });
		const a = new GameAudio();
		a.setVolumes({ master: 1, music: 1, sfx: 1, muted: true });
		a.unlock();
		const before = oscillators;
		a.play('flap');
		a.play('achievement');
		expect(oscillators).toBe(before);
	});
});
