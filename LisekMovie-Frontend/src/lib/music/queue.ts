/**
 * Faza 28 — the pure parts of the player: the play order with shuffle,
 * what comes next with repeat, moving items in the queue, and timed
 * lyrics (LRC).
 */

export type Repeat = 'off' | 'all' | 'one';

/** A shuffled order that starts with `first` (the track playing now). */
export function shuffledOrder(length: number, first: number, random: () => number = Math.random): number[] {
	const rest = [...Array(length).keys()].filter((i) => i !== first);
	for (let i = rest.length - 1; i > 0; i--) {
		const j = Math.floor(random() * (i + 1));
		[rest[i], rest[j]] = [rest[j], rest[i]];
	}
	return first >= 0 && first < length ? [first, ...rest] : rest;
}

/**
 * The position in `order` after `at`. `auto`: the track ended by itself
 * (repeat one plays it again). `null`: the queue is over.
 */
export function nextPosition(at: number, length: number, repeat: Repeat, auto: boolean): number | null {
	if (length === 0) return null;
	if (auto && repeat === 'one') return at;
	if (at + 1 < length) return at + 1;
	return repeat === 'off' ? null : 0;
}

export function previousPosition(at: number, length: number, repeat: Repeat): number {
	if (at > 0) return at - 1;
	return repeat === 'all' && length > 0 ? length - 1 : 0;
}

/** Moves one item; returns a new array. */
export function moveItem<T>(list: T[], from: number, to: number): T[] {
	if (from < 0 || from >= list.length || to < 0 || to >= list.length || from === to) return list;
	const copy = [...list];
	const [item] = copy.splice(from, 1);
	copy.splice(to, 0, item);
	return copy;
}

/** Where index `current` ends up after moving `from` to `to`. */
export function followMove(current: number, from: number, to: number): number {
	if (current === from) return to;
	if (from < current && to >= current) return current - 1;
	if (from > current && to <= current) return current + 1;
	return current;
}

export interface LyricLine {
	time: number;
	text: string;
}

/** `[mm:ss.xx]text` lines (several stamps per line allowed), sorted. */
export function parseLrc(text: string): LyricLine[] {
	const out: LyricLine[] = [];
	const stamp = /\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]/g;
	for (const raw of text.split(/\r?\n/)) {
		const times: number[] = [];
		let last = 0;
		for (const m of raw.matchAll(stamp)) {
			const frac = m[3] ? Number(m[3]) / 10 ** m[3].length : 0;
			times.push(Number(m[1]) * 60 + Number(m[2]) + frac);
			last = (m.index ?? 0) + m[0].length;
		}
		if (times.length === 0) continue;
		const line = raw.slice(last).trim();
		for (const time of times) out.push({ time, text: line });
	}
	return out.sort((a, b) => a.time - b.time);
}

/** The line being sung at `seconds` (-1 before the first). */
export function currentLine(lines: LyricLine[], seconds: number): number {
	let found = -1;
	for (let i = 0; i < lines.length; i++) {
		if (lines[i].time <= seconds + 0.05) found = i;
		else break;
	}
	return found;
}
