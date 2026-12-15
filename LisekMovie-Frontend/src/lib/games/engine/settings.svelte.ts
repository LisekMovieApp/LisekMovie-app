/**
 * Faza 38 — the player's game settings: kept on the server (the same on
 * every device), with a copy in localStorage for when the server cannot
 * be reached. Saving is debounced.
 */
import { fetchMe, saveSettings, type PlayerSettings } from './api';

const KEY = 'lisek.games.settings';

export function defaults(): PlayerSettings {
	return {
		master: 0.8,
		music: 0.6,
		sfx: 0.8,
		muted: false,
		reduced_motion: false,
		colorblind: false,
		difficulty: {},
		mode: {},
		skin: 'rudy',
		theme: 'las',
		hidden: false,
		eye_excluded_libraries: [],
		keys: {}
	};
}

function readLocal(): PlayerSettings | null {
	try {
		const raw = localStorage.getItem(KEY);
		return raw ? { ...defaults(), ...(JSON.parse(raw) as Partial<PlayerSettings>) } : null;
	} catch {
		return null;
	}
}

function writeLocal(s: PlayerSettings) {
	try {
		localStorage.setItem(KEY, JSON.stringify(s));
	} catch {
		/* Storage may be blocked: the server copy is enough. */
	}
}

class GameSettingsStore {
	value = $state<PlayerSettings>(defaults());
	unlocked = $state<string[]>([]);
	loaded = $state(false);
	offline = $state(false);
	#timer: ReturnType<typeof setTimeout> | null = null;
	#token = '';
	/** Faza 40: a change not yet on the server (the server copy must not undo it). */
	#dirty = false;
	#listeners = new Set<(v: PlayerSettings) => void>();
	#watching = false;

	/**
	 * Faza 40: the one source of truth for the sound (and the rest). Code
	 * outside Svelte components — the audio engine — subscribes here and is
	 * called at once with the current value, then on every change: a click,
	 * the server's copy arriving later, another tab.
	 */
	subscribe(fn: (v: PlayerSettings) => void): () => void {
		this.#listeners.add(fn);
		this.#watch();
		fn(this.value);
		return () => this.#listeners.delete(fn);
	}

	#set(v: PlayerSettings) {
		this.value = v;
		for (const fn of this.#listeners) fn(v);
	}

	/** Another tab changed the settings: follow it (no reload). */
	#watch() {
		if (this.#watching || typeof window === 'undefined') return;
		this.#watching = true;
		window.addEventListener('storage', (e) => {
			if (e.key !== KEY || !e.newValue) return;
			const other = readLocal();
			if (other) this.#set(other);
		});
	}

	async load(token: string): Promise<void> {
		this.#token = token;
		this.#watch();
		const local = readLocal();
		if (local) this.#set(local);
		try {
			const me = await fetchMe(token);
			// A change still on its way to the server wins over the server's older copy.
			if (!this.#dirty) {
				this.#set({ ...defaults(), ...me.settings });
				writeLocal(this.value);
			}
			this.unlocked = me.achievements.map((a) => a.achievement);
			this.offline = false;
		} catch {
			this.offline = true;
		}
		this.loaded = true;
	}

	/** Changes and saves (after a short pause). */
	update(patch: Partial<PlayerSettings>): void {
		this.#dirty = true;
		this.#set({ ...this.value, ...patch });
		writeLocal(this.value);
		if (this.#timer) clearTimeout(this.#timer);
		this.#timer = setTimeout(() => void this.flush(), 400);
	}

	async flush(): Promise<void> {
		if (this.#timer) clearTimeout(this.#timer);
		this.#timer = null;
		if (!this.#token || !this.#dirty) return;
		const sent = this.value;
		try {
			const saved = { ...defaults(), ...(await saveSettings(this.#token, sent)) };
			// Changed again while saving: keep the newer local value.
			if (this.value === sent) {
				this.#dirty = false;
				this.#set(saved);
				writeLocal(this.value);
			}
			this.offline = false;
		} catch {
			this.offline = true;
		}
	}
}

export const gameSettings = new GameSettingsStore();
