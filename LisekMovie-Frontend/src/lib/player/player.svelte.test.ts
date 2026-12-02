// Faza 31 — the audio bar holds at most the playing file and the next one.
// Before the fix a finished part and a preload that was no longer next kept
// their `src` (and their download) after `removeAttribute('src')`, and a
// restored, paused queue downloaded the whole file.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import type { BookDetail } from '$lib/audiobooks/api';

vi.mock('$lib/auth', () => ({ getSessionCookieClientSide: () => 'tok', buildAuthHeader: () => ({}) }));
vi.mock('$lib/audiobooks/api', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/audiobooks/api')>();
	return { ...actual, saveProgress: vi.fn(async () => undefined), fetchBook: vi.fn() };
});

const loads = vi.fn();

beforeEach(() => {
	loads.mockReset();
	HTMLMediaElement.prototype.play = vi.fn(async function (this: HTMLMediaElement) {
		this.dispatchEvent(new Event('play'));
	});
	HTMLMediaElement.prototype.pause = vi.fn();
	HTMLMediaElement.prototype.load = function (this: HTMLMediaElement) {
		loads(this.getAttribute('src'));
	};
});

function book(): BookDetail {
	const file = (n: number) => ({ id: `f${n}`, duration_seconds: 100, offset_seconds: (n - 1) * 100, native: true, name: `${n}.mp3` });
	return {
		book: { id: 'b1', title: 'Lalka', author: 'Prus', duration_seconds: 300, position_seconds: 0, finished: false, has_cover: false, speed: 1 },
		files: [file(1), file(2), file(3)],
		chapters: [],
		bookmarks: []
	} as unknown as BookDetail;
}

function audios(): HTMLAudioElement[] {
	// The player keeps its two elements private; they are the only Audio()s.
	return created;
}
const created: HTMLAudioElement[] = [];
const RealAudio = globalThis.Audio;
globalThis.Audio = function () {
	const el = new RealAudio();
	created.push(el);
	return el;
} as unknown as typeof Audio;

describe('audio bar connections', () => {
	it('a paused restore reads only metadata; playing loads the file', async () => {
		const { player } = await import('./player.svelte');
		player.playBook(book(), 0, false);
		const [active] = audios();
		expect(active.preload).toBe('metadata');
		player.toggle();
		expect(active.preload).toBe('auto');
		player.clear();
	});

	it('a preload that is no longer next is let go', async () => {
		const { player } = await import('./player.svelte');
		player.playBook(book(), 0, true);
		const [a, b] = audios();
		// 15 s before the end of part 1 the next part is loaded ahead.
		Object.defineProperty(a, 'currentTime', { configurable: true, get: () => 85, set: () => {} });
		a.dispatchEvent(new Event('timeupdate'));
		expect(b.getAttribute('src')).toContain('/api/audiobooks/files/f2/stream');
		expect(player.loadingSources).toHaveLength(2);
		// Jumping to part 3: part 2 is not next any more.
		player.seekBook(250);
		expect(b.getAttribute('src')).toBeNull();
		expect(loads).toHaveBeenCalledWith(null);
		expect(player.loadingSources).toHaveLength(1);
		expect(player.loadingSources[0]).toContain('/f3/');
		player.clear();
	});

	it('a finished part gives its download back when the next one starts', async () => {
		const { player } = await import('./player.svelte');
		player.playBook(book(), 0, true);
		const [a, b] = audios();
		Object.defineProperty(a, 'currentTime', { configurable: true, get: () => 90, set: () => {} });
		a.dispatchEvent(new Event('timeupdate'));
		expect(b.getAttribute('src')).toContain('/f2/');
		loads.mockReset();
		a.dispatchEvent(new Event('ended'));
		expect(a.getAttribute('src')).toBeNull();
		expect(loads).toHaveBeenCalledTimes(1);
		expect(player.loadingSources).toEqual([b.getAttribute('src')]);
		player.clear();
	});
});
