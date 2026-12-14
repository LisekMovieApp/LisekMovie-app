/**
 * Faza 39 — the device the games run on: TV mode (big type, overscan,
 * remote control) and low graphics quality (fewer particles and layers).
 * Both are per device (a TV and a phone of the same account differ), so
 * they live in this browser's storage, not on the server. `auto` detects:
 * a TV by its browser (Android TV, Fire TV, Tizen, webOS, …) or a pointer
 * that cannot point; low quality by frames that come too slowly.
 */
export type DeviceChoice = 'auto' | 'on' | 'off';

const KEY = 'lisek.games.device';

/** A TV browser by its user agent (Android TV / Google TV, Fire TV, Tizen, webOS, BRAVIA, HbbTV). */
export function isTvAgent(ua: string): boolean {
	return /Android TV|GoogleTV|AFT[A-Z0-9]|BRAVIA|SMART-TV|SmartTV|Tizen|Web0S|webOS|HbbTV|CrKey|AndroidTV|LisekMovie[ -]?(Android[ -]?)?TV/i.test(
		ua
	);
}

export function detectTv(): boolean {
	if (typeof window === 'undefined') return false;
	if (isTvAgent(navigator.userAgent)) return true;
	// A big screen driven without a pointer (a remote's D-pad).
	return window.matchMedia?.('(pointer: none)').matches === true && window.innerWidth >= 900;
}

/** Average frame time (ms) above which the game drops to low quality. */
export const SLOW_FRAME_MS = 26;

class DeviceStore {
	tv = $state<DeviceChoice>('auto');
	quality = $state<DeviceChoice>('auto');
	/** Set while playing when frames come too slowly (this visit only). */
	slow = $state(false);
	#detected = $state(false);

	load(): void {
		this.#detected = detectTv();
		try {
			const raw = JSON.parse(localStorage.getItem(KEY) ?? '{}') as {
				tv?: DeviceChoice;
				quality?: DeviceChoice;
			};
			if (raw.tv === 'on' || raw.tv === 'off' || raw.tv === 'auto') this.tv = raw.tv;
			if (raw.quality === 'on' || raw.quality === 'off' || raw.quality === 'auto')
				this.quality = raw.quality;
		} catch {
			/* Storage blocked: the defaults. */
		}
	}

	set(patch: { tv?: DeviceChoice; quality?: DeviceChoice }): void {
		if (patch.tv) this.tv = patch.tv;
		if (patch.quality) this.quality = patch.quality;
		try {
			localStorage.setItem(KEY, JSON.stringify({ tv: this.tv, quality: this.quality }));
		} catch {
			/* Not kept: fine for this visit. */
		}
	}

	get tvOn(): boolean {
		return this.tv === 'on' || (this.tv === 'auto' && this.#detected);
	}

	/** Low graphics quality: chosen, or automatic after slow frames. */
	get low(): boolean {
		return this.quality === 'on' || (this.quality === 'auto' && (this.slow || this.tvOn));
	}
}

export const device = new DeviceStore();

/** Watches frame times; calls `onSlow` once when the average stays too high. */
export class FrameMeter {
	#avg = 16.7;
	#last = 0;
	#count = 0;
	#fired = false;

	frame(now: number, onSlow: () => void): void {
		if (this.#last) {
			const dt = Math.min(200, now - this.#last);
			this.#avg = this.#avg * 0.97 + dt * 0.03;
			this.#count++;
			if (!this.#fired && this.#count > 180 && this.#avg > SLOW_FRAME_MS) {
				this.#fired = true;
				onSlow();
			}
		}
		this.#last = now;
	}

	/** After a pause the gap is not a slow frame. */
	reset(): void {
		this.#last = 0;
	}
}
