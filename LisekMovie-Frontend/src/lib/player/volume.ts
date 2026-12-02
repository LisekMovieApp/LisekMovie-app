/**
 * Faza 31 — one volume model for every video player (films, series, live
 * TV and IPTV channels). Before this the live TV player had only a mute
 * button: no slider, no arrow keys, nothing remembered, so a channel was
 * either silent or at 100%. The level lives in the same `lisek.player`
 * entry as the rest of the video preferences, so a film and a channel share
 * one volume; the music / audiobook bar keeps its own (see player.svelte.ts).
 */
import { loadPreferences, savePreferences } from './preferences';

export interface VolumeState {
	volume: number;
	muted: boolean;
}

/** What one arrow key press changes. */
export const KEY_STEP = 0.1;
/** What one notch of the mouse wheel changes. */
export const WHEEL_STEP = 0.05;

export function clampVolume(value: number): number {
	if (!Number.isFinite(value)) return 1;
	return Math.min(1, Math.max(0, Math.round(value * 100) / 100));
}

/** A level picked on the slider; 0 means muted, anything else unmutes. */
export function setLevel(value: number): VolumeState {
	const volume = clampVolume(value);
	return { volume, muted: volume === 0 };
}

/** Up / down from what is heard (a muted player starts from 0). */
export function stepVolume(state: VolumeState, delta: number): VolumeState {
	return setLevel((state.muted ? 0 : state.volume) + delta);
}

/** Mute, or unmute to the last level (half when that level was 0). */
export function toggleMuted(state: VolumeState): VolumeState {
	if (!state.muted) return { volume: state.volume, muted: true };
	return { volume: state.volume === 0 ? 0.5 : state.volume, muted: false };
}

/** Writes only what differs, so no needless `volumechange` loop. */
export function applyVolume(element: HTMLMediaElement, state: VolumeState) {
	if (element.volume !== state.volume) element.volume = state.volume;
	if (element.muted !== state.muted) element.muted = state.muted;
}

export function readVolume(element: HTMLMediaElement): VolumeState {
	return { volume: clampVolume(element.volume), muted: element.muted };
}

export function volumeIconOf(state: VolumeState): 'muted' | 'volume_low' | 'volume' {
	return state.muted || state.volume === 0 ? 'muted' : state.volume < 0.5 ? 'volume_low' : 'volume';
}

/** The level a video player starts with. */
export function loadVideoVolume(): VolumeState {
	const prefs = loadPreferences();
	return { volume: prefs.volume, muted: prefs.muted };
}

/** Keeps the other video preferences as they are. */
export function saveVideoVolume(state: VolumeState) {
	const prefs = loadPreferences();
	if (prefs.volume === state.volume && prefs.muted === state.muted) return;
	savePreferences({ ...prefs, volume: state.volume, muted: state.muted });
}

/** The change one wheel event asks for: up is louder; sideways scrolls are ignored. */
export function wheelDelta(event: Pick<WheelEvent, 'deltaY' | 'deltaX'>): number {
	if (Math.abs(event.deltaY) <= Math.abs(event.deltaX) || event.deltaY === 0) return 0;
	return event.deltaY < 0 ? WHEEL_STEP : -WHEEL_STEP;
}
