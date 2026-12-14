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

	async load(token: string): Promise<void> {
		this.#token = token;
		const local = readLocal();
		if (local) this.value = local;
		try {
			const me = await fetchMe(token);
			this.value = { ...defaults(), ...me.settings };
			this.unlocked = me.achievements.map((a) => a.achievement);
			this.offline = false;
			writeLocal(this.value);
		} catch {
			this.offline = true;
		}
		this.loaded = true;
	}

	/** Changes and saves (after a short pause). */
	update(patch: Partial<PlayerSettings>): void {
		this.value = { ...this.value, ...patch };
		writeLocal(this.value);
		if (this.#timer) clearTimeout(this.#timer);
		this.#timer = setTimeout(() => void this.flush(), 400);
	}

	async flush(): Promise<void> {
		if (this.#timer) clearTimeout(this.#timer);
		this.#timer = null;
		if (!this.#token) return;
		try {
			this.value = { ...defaults(), ...(await saveSettings(this.#token, this.value)) };
			this.offline = false;
			writeLocal(this.value);
		} catch {
			this.offline = true;
		}
	}
}

export const gameSettings = new GameSettingsStore();
