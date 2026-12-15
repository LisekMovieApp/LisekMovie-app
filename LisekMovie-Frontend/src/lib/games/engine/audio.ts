/**
 * Faza 38 — sound without files: every effect and every music loop is
 * synthesized here with the Web Audio API (oscillators, noise, envelopes)
 * from notes written in this file. Nothing is downloaded, so there is no
 * licence to worry about.
 *
 * - Starts only after a gesture (browsers' autoplay policy): `unlock()`.
 * - Master, music and effects volumes are separate; `muted` silences all.
 * - Library music wins: while the Faza 28 player bar is playing, the game's
 *   music does not start (and stops if the bar starts); effects still play.
 * - Faza 40: one engine for the whole app (`sharedAudio()`), subscribed to
 *   the game settings store — the same store the mute icon reads — so the
 *   volumes and `muted` reach the gain nodes when the engine is made, when
 *   the server's copy arrives later and on every change. Muting zeroes the
 *   master gain, the one way out to the speakers, so nothing bypasses it.
 */
import { player } from '$lib/player/player.svelte';
import { gameSettings } from './settings.svelte';

export type Sfx =
	| 'flap'
	| 'point'
	| 'coin'
	| 'power'
	| 'hit'
	| 'shield'
	| 'click'
	| 'eat'
	| 'golden'
	| 'correct'
	| 'wrong'
	| 'zoom'
	| 'achievement'
	| 'start'
	| 'gameover';

/** A music loop: 16th-note steps, MIDI notes (0 = rest). */
interface Track {
	bpm: number;
	lead: number[];
	bass: number[];
	/** k kick, s snare, h hat, - rest. */
	drums: string;
	leadWave: OscillatorType;
	pad?: number[][];
}

const C = 60;
// Original melodies (written for Lisek, in C major / A minor).
const TRACKS: Record<string, Track> = {
	flappy: {
		bpm: 132,
		leadWave: 'square',
		lead: [
			C + 7,
			0,
			C + 12,
			0,
			C + 11,
			C + 7,
			0,
			C + 4,
			C + 5,
			0,
			C + 7,
			0,
			C + 9,
			0,
			C + 7,
			0,
			C + 4,
			0,
			C + 7,
			0,
			C + 9,
			C + 7,
			0,
			C + 5,
			C + 4,
			0,
			C + 2,
			0,
			C,
			0,
			0,
			0
		],
		bass: [
			C - 24,
			0,
			0,
			C - 24,
			0,
			0,
			C - 17,
			0,
			C - 19,
			0,
			0,
			C - 19,
			0,
			0,
			C - 17,
			0,
			C - 15,
			0,
			0,
			C - 15,
			0,
			0,
			C - 17,
			0,
			C - 19,
			0,
			0,
			C - 19,
			0,
			C - 17,
			0,
			0
		],
		drums: 'k-h-s-h-k-h-s-hhk-h-s-h-k-h-s-hh'
	},
	snake: {
		bpm: 112,
		leadWave: 'triangle',
		lead: [
			C + 9,
			0,
			C + 12,
			C + 9,
			0,
			C + 7,
			0,
			C + 4,
			0,
			C + 7,
			C + 9,
			0,
			C + 4,
			0,
			C + 2,
			0,
			C + 4,
			0,
			C + 7,
			C + 4,
			0,
			C + 2,
			0,
			C,
			0,
			C + 2,
			C + 4,
			0,
			C - 3,
			0,
			0,
			0
		],
		bass: [
			C - 15,
			0,
			C - 15,
			0,
			C - 20,
			0,
			C - 20,
			0,
			C - 22,
			0,
			C - 22,
			0,
			C - 17,
			0,
			C - 17,
			0,
			C - 15,
			0,
			C - 15,
			0,
			C - 20,
			0,
			C - 20,
			0,
			C - 22,
			0,
			C - 17,
			0,
			C - 15,
			0,
			0,
			0
		],
		drums: 'k---s-k-k---s---k---s-k-k-h-s-hh'
	},
	eye: {
		bpm: 72,
		leadWave: 'sine',
		lead: [
			C + 16,
			0,
			0,
			0,
			C + 14,
			0,
			0,
			0,
			C + 12,
			0,
			0,
			0,
			C + 11,
			0,
			0,
			0,
			C + 9,
			0,
			0,
			0,
			C + 11,
			0,
			0,
			0,
			C + 12,
			0,
			0,
			0,
			0,
			0,
			0,
			0
		],
		bass: [
			C - 15,
			0,
			0,
			0,
			0,
			0,
			0,
			0,
			C - 19,
			0,
			0,
			0,
			0,
			0,
			0,
			0,
			C - 24,
			0,
			0,
			0,
			0,
			0,
			0,
			0,
			C - 17,
			0,
			0,
			0,
			0,
			0,
			0,
			0
		],
		drums: '--------------------------------',
		pad: [
			[C - 3, C, C + 4],
			[C - 5, C - 1, C + 2],
			[C - 7, C - 3, C],
			[C - 8, C - 5, C - 1]
		]
	},
	title: {
		bpm: 90,
		leadWave: 'triangle',
		lead: [C + 12, 0, C + 7, 0, C + 9, 0, C + 4, 0, C + 5, 0, C + 9, 0, C + 7, 0, 0, 0],
		bass: [C - 24, 0, 0, 0, C - 15, 0, 0, 0, C - 19, 0, 0, 0, C - 17, 0, 0, 0],
		drums: 'k-------s-------'
	}
};

const freq = (midi: number) => 440 * Math.pow(2, (midi - 69) / 12);

export class GameAudio {
	#ctx: AudioContext | null = null;
	#master: GainNode | null = null;
	#music: GainNode | null = null;
	#sfx: GainNode | null = null;
	#noise: AudioBuffer | null = null;
	#timer: ReturnType<typeof setInterval> | null = null;
	#track: Track | null = null;
	#stepIndex = 0;
	#nextTime = 0;
	tempo = 1;
	volumes = { master: 0.8, music: 0.6, sfx: 0.8, muted: false };
	/** Music was not started because the library player is playing. */
	blocked = false;

	/** Creates the audio graph; call from a click, key or touch. */
	unlock(): void {
		if (typeof window === 'undefined') return;
		try {
			if (!this.#ctx) {
				const Ctx =
					window.AudioContext ??
					(window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
				if (!Ctx) return;
				const ctx = new Ctx();
				this.#ctx = ctx;
				this.#master = ctx.createGain();
				const comp = ctx.createDynamicsCompressor();
				this.#master.connect(comp).connect(ctx.destination);
				this.#music = ctx.createGain();
				this.#sfx = ctx.createGain();
				this.#music.connect(this.#master);
				this.#sfx.connect(this.#master);
				// Born with the stored volumes: no burst at full volume before the ramp.
				this.#master.gain.value = this.volumes.muted ? 0 : this.volumes.master;
				this.#music.gain.value = this.volumes.music * 0.35;
				this.#sfx.gain.value = this.volumes.sfx * 0.6;
				const len = ctx.sampleRate;
				this.#noise = ctx.createBuffer(1, len, ctx.sampleRate);
				const data = this.#noise.getChannelData(0);
				for (let i = 0; i < len; i++) data[i] = Math.random() * 2 - 1;
				this.apply();
			}
			if (this.#ctx.state === 'suspended') void this.#ctx.resume();
		} catch {
			this.#ctx = null;
		}
	}

	get ready(): boolean {
		return this.#ctx !== null;
	}

	setVolumes(v: { master: number; music: number; sfx: number; muted: boolean }): void {
		this.volumes = { ...v };
		this.apply();
	}

	apply(): void {
		if (!this.#ctx || !this.#master || !this.#music || !this.#sfx) return;
		const t = this.#ctx.currentTime;
		const v = this.volumes;
		if (v.muted) {
			// Silence at once (a ramp would let the first notes through).
			this.#master.gain.cancelScheduledValues(t);
			this.#master.gain.setValueAtTime(0, t);
		} else this.#master.gain.setTargetAtTime(v.master, t, 0.02);
		this.#music.gain.setTargetAtTime(v.music * 0.35, t, 0.05);
		this.#sfx.gain.setTargetAtTime(v.sfx * 0.6, t, 0.02);
	}

	#tone(
		f: number,
		start: number,
		dur: number,
		type: OscillatorType,
		gain: number,
		out: AudioNode,
		slideTo?: number
	) {
		const ctx = this.#ctx!;
		const o = ctx.createOscillator();
		const g = ctx.createGain();
		o.type = type;
		o.frequency.setValueAtTime(f, start);
		if (slideTo) o.frequency.exponentialRampToValueAtTime(slideTo, start + dur);
		g.gain.setValueAtTime(0.0001, start);
		g.gain.exponentialRampToValueAtTime(gain, start + 0.01);
		g.gain.exponentialRampToValueAtTime(0.0001, start + dur);
		o.connect(g).connect(out);
		o.start(start);
		o.stop(start + dur + 0.05);
	}

	#burst(
		start: number,
		dur: number,
		gain: number,
		out: AudioNode,
		cutoff = 1200,
		sweepTo?: number
	) {
		const ctx = this.#ctx!;
		const src = ctx.createBufferSource();
		src.buffer = this.#noise;
		const filter = ctx.createBiquadFilter();
		filter.type = 'lowpass';
		filter.frequency.setValueAtTime(cutoff, start);
		if (sweepTo) filter.frequency.exponentialRampToValueAtTime(sweepTo, start + dur);
		const g = ctx.createGain();
		g.gain.setValueAtTime(gain, start);
		g.gain.exponentialRampToValueAtTime(0.0001, start + dur);
		src.connect(filter).connect(g).connect(out);
		src.start(start);
		src.stop(start + dur + 0.05);
	}

	/** An effect; `pitch` raises it in semitones (a series of treats). */
	play(name: Sfx, pitch = 0): void {
		const ctx = this.#ctx;
		const out = this.#sfx;
		if (!ctx || !out || this.volumes.muted) return;
		const t = ctx.currentTime + 0.005;
		const p = Math.pow(2, pitch / 12);
		switch (name) {
			case 'flap':
				this.#tone(320 * p, t, 0.09, 'triangle', 0.35, out, 640 * p);
				this.#burst(t, 0.06, 0.12, out, 3000, 800);
				break;
			case 'point':
				this.#tone(880, t, 0.07, 'square', 0.18, out);
				this.#tone(1320, t + 0.06, 0.09, 'square', 0.16, out);
				break;
			case 'coin':
				this.#tone(1046 * p, t, 0.06, 'sine', 0.3, out);
				this.#tone(1568 * p, t + 0.05, 0.12, 'sine', 0.25, out);
				break;
			case 'power':
				[0, 4, 7, 12].forEach((s, i) =>
					this.#tone(523 * Math.pow(2, s / 12), t + i * 0.05, 0.12, 'square', 0.14, out)
				);
				break;
			case 'shield':
				this.#tone(220, t, 0.25, 'sawtooth', 0.12, out, 880);
				break;
			case 'hit':
				this.#burst(t, 0.35, 0.5, out, 900, 120);
				this.#tone(180, t, 0.3, 'sine', 0.5, out, 50);
				break;
			case 'click':
				this.#tone(1400, t, 0.03, 'square', 0.08, out);
				break;
			case 'eat':
				this.#tone(520 * p, t, 0.07, 'triangle', 0.3, out, 780 * p);
				break;
			case 'golden':
				[0, 7, 12, 19].forEach((s, i) =>
					this.#tone(660 * Math.pow(2, s / 12), t + i * 0.04, 0.1, 'sine', 0.22, out)
				);
				break;
			case 'correct':
				[0, 4, 7, 12].forEach((s, i) =>
					this.#tone(392 * Math.pow(2, s / 12), t + i * 0.07, 0.25, 'triangle', 0.25, out)
				);
				break;
			case 'wrong':
				this.#tone(233, t, 0.18, 'sawtooth', 0.15, out);
				this.#tone(220, t + 0.15, 0.3, 'sawtooth', 0.15, out);
				break;
			case 'zoom':
				this.#burst(t, 0.3, 0.2, out, 400, 5000);
				break;
			case 'achievement':
				[0, 4, 7, 12, 16].forEach((s, i) =>
					this.#tone(523 * Math.pow(2, s / 12), t + i * 0.09, 0.3, 'square', 0.13, out)
				);
				break;
			case 'start':
				this.#tone(440, t, 0.1, 'triangle', 0.2, out, 880);
				break;
			case 'gameover':
				[12, 7, 3, 0].forEach((s, i) =>
					this.#tone(330 * Math.pow(2, s / 12), t + i * 0.12, 0.22, 'triangle', 0.2, out)
				);
				break;
		}
	}

	/** Starts a music loop (`flappy`, `snake`, `eye`, `title`), unless library music plays. */
	music(name: keyof typeof TRACKS | null): void {
		this.#stopMusic();
		if (!name || !this.#ctx) return;
		if (player.playing) {
			this.blocked = true;
			return;
		}
		this.blocked = false;
		this.#track = TRACKS[name];
		this.#stepIndex = 0;
		this.#nextTime = this.#ctx.currentTime + 0.1;
		this.#timer = setInterval(() => this.#schedule(), 25);
	}

	#stopMusic() {
		if (this.#timer) clearInterval(this.#timer);
		this.#timer = null;
		this.#track = null;
	}

	#schedule() {
		const ctx = this.#ctx;
		const track = this.#track;
		const out = this.#music;
		if (!ctx || !track || !out) return;
		if (player.playing) {
			// The library player started: its music wins.
			this.blocked = true;
			this.#stopMusic();
			return;
		}
		const stepDur = 60 / (track.bpm * this.tempo) / 4;
		while (this.#nextTime < ctx.currentTime + 0.12) {
			const i = this.#stepIndex;
			const t = this.#nextTime;
			const lead = track.lead[i % track.lead.length];
			if (lead) this.#tone(freq(lead), t, stepDur * 1.6, track.leadWave, 0.12, out);
			const bass = track.bass[i % track.bass.length];
			if (bass) this.#tone(freq(bass), t, stepDur * 1.8, 'triangle', 0.22, out);
			const d = track.drums[i % track.drums.length];
			if (d === 'k') this.#tone(120, t, 0.12, 'sine', 0.5, out, 45);
			else if (d === 's') this.#burst(t, 0.1, 0.18, out, 2500);
			else if (d === 'h') this.#burst(t, 0.03, 0.06, out, 9000);
			if (track.pad && i % 16 === 0) {
				const chord = track.pad[Math.floor(i / 16) % track.pad.length];
				for (const n of chord) this.#tone(freq(n), t, stepDur * 15, 'sine', 0.05, out);
			}
			this.#stepIndex++;
			this.#nextTime += stepDur;
		}
	}

	/** Leaving a game page: the music stops, the context sleeps (one engine stays). */
	stop(): void {
		this.#stopMusic();
		this.suspend();
	}

	/** The master gain right now (tests, diagnostics). */
	get masterGain(): number | null {
		return this.#master ? this.#master.gain.value : null;
	}

	suspend(): void {
		void this.#ctx?.suspend().catch(() => undefined);
	}

	resume(): void {
		void this.#ctx?.resume().catch(() => undefined);
	}

	dispose(): void {
		this.#stopMusic();
		const ctx = this.#ctx;
		this.#ctx = null;
		void ctx?.close().catch(() => undefined);
	}
}

let shared: GameAudio | null = null;

/**
 * Faza 40: the app's one audio engine, following the game settings store.
 * Pages call `stop()` when they go, never `dispose()`: coming back reuses
 * the same context (no second, unmuted "ghost" stream).
 */
export function sharedAudio(): GameAudio {
	if (!shared) {
		const audio = new GameAudio();
		gameSettings.subscribe((s) =>
			audio.setVolumes({ master: s.master, music: s.music, sfx: s.sfx, muted: s.muted })
		);
		shared = audio;
	}
	return shared;
}
