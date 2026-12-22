/**
 * Faza 49 — walking a playlist. The player's address carries the playlist
 * (`/watch/{item}?playlist={id}`) and, when shuffled, the seed of the order
 * (`&shuffle={seed}`), so a reload or "Back" stays in the same queue.
 */
import type { PlaylistItem } from './api';

/** A stable order for a seed (mulberry32 and Fisher–Yates). */
export function shuffled<T>(items: readonly T[], seed: number): T[] {
	let a = seed >>> 0;
	const random = () => {
		a = (a + 0x6d2b79f5) >>> 0;
		let t = Math.imul(a ^ (a >>> 15), 1 | a);
		t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
	const out = [...items];
	for (let i = out.length - 1; i > 0; i--) {
		const j = Math.floor(random() * (i + 1));
		[out[i], out[j]] = [out[j], out[i]];
	}
	return out;
}

export function inOrder(items: readonly PlaylistItem[], seed: number | null): PlaylistItem[] {
	return seed === null ? [...items] : shuffled(items, seed);
}

/** The next item whose file is there; null at the end of the list. */
export function nextAfter(queue: readonly PlaylistItem[], currentId: string): PlaylistItem | null {
	const index = queue.findIndex((item) => item.id === currentId);
	if (index === -1) return null;
	return queue.slice(index + 1).find((item) => item.available) ?? null;
}

export function firstPlayable(queue: readonly PlaylistItem[]): PlaylistItem | null {
	return queue.find((item) => item.available) ?? null;
}

/**
 * Where "Kontynuuj" goes: the first item not watched yet. Null when nothing
 * was started, or everything was watched: then there is only "Odtwórz".
 */
export function continueAt(items: readonly PlaylistItem[]): PlaylistItem | null {
	const started = items.some((item) => item.watched || item.position_seconds > 0);
	return started ? (items.find((item) => item.available && !item.watched) ?? null) : null;
}

/** `?shuffle=`: a whole number, or no shuffling. */
export function seedOf(value: string | null): number | null {
	return value !== null && /^\d{1,10}$/.test(value) ? Number(value) : null;
}

export function watchQuery(playlistId: string, seed: number | null): string {
	return `?playlist=${encodeURIComponent(playlistId)}${seed === null ? '' : `&shuffle=${seed}`}`;
}

/** `items` with the one at `from` moved to `to`. */
export function moved<T>(items: readonly T[], from: number, to: number): T[] {
	const out = [...items];
	const [item] = out.splice(from, 1);
	out.splice(to, 0, item);
	return out;
}
