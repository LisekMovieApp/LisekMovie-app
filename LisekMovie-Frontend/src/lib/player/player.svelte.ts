/**
 * Faza 28 — the one audio player of the app: music (a queue of tracks)
 * or an audiobook (its files played one after another in book time). It
 * lives outside every page, so playback goes on while the user browses;
 * the bar (`PlayerBar.svelte`) sits in the root layout.
 *
 * Two `<audio>` elements take turns: while a track plays, the next one
 * is loaded in the other, so the change is nearly gapless. Formats a
 * browser cannot decode come from the server through ffmpeg (`native:
 * false`); those seek by asking for the stream again from that second.
 *
 * The music queue (ids, position, settings) is remembered in this
 * browser; an audiobook's position is saved on the server, so another
 * device continues where this one stopped.
 */
import { getSessionCookieClientSide } from '$lib/auth';
import { imageUrl, withWidth } from '$lib/media/api';
import { coverUrl, lookupTracks, streamUrl, type Track } from '$lib/music/api';
import {
	fetchBook,
	fileStream,
	locate,
	chapterAt,
	saveProgress,
	bookCover,
	type BookDetail
} from '$lib/audiobooks/api';
import { BEAT_INTERVAL_MS, reportListening } from '$lib/stats/listening';
import {
	followMove,
	moveItem,
	nextPosition,
	previousPosition,
	shuffledOrder,
	type Repeat
} from '$lib/music/queue';

const STORAGE_KEY = 'lisek.player.v1';
const SKIP_KEY = 'lisek.player.skips';

export interface QueueItem {
	key: string;
	title: string;
	subtitle: string;
	albumId: string | null;
	albumTitle: string | null;
	artistId: string | null;
	duration: number;
	native: boolean;
	/** Book time where this file starts (0 for music). */
	offset: number;
	liked: boolean;
	hasLyrics: boolean;
}

function fromTrack(t: Track): QueueItem {
	return {
		key: t.id,
		title: t.title,
		subtitle: t.artist,
		albumId: t.album_id,
		albumTitle: t.album,
		artistId: t.artist_id,
		duration: t.duration_seconds ?? 0,
		native: t.native,
		offset: 0,
		liked: t.liked,
		hasLyrics: t.has_lyrics
	};
}

export type Sleep =
	{ kind: 'minutes'; until: number } | { kind: 'chapter'; chapter: number } | null;

function storage(): Storage | null {
	try {
		return typeof localStorage === 'undefined' ? null : localStorage;
	} catch {
		return null;
	}
}

class Player {
	mode = $state<'music' | 'book'>('music');
	items = $state<QueueItem[]>([]);
	/** Item indexes in play order (shuffled or not). */
	order = $state<number[]>([]);
	/** Position in `order`. */
	at = $state(0);
	playing = $state(false);
	loading = $state(false);
	/** Seconds into the current item. */
	time = $state(0);
	volume = $state(1);
	muted = $state(false);
	shuffle = $state(false);
	repeat = $state<Repeat>('off');
	speed = $state(1);
	book = $state<BookDetail | null>(null);
	sleep = $state<Sleep>(null);
	failed = $state(false);
	skipBack = $state(15);
	skipForward = $state(30);

	#audios: HTMLAudioElement[] = [];
	#active = 0;
	/** The stream of a converted file starts at this second. */
	#startOffset = 0;
	#preloadedKey: string | null = null;
	#token = '';
	#lastSave = 0;
	#restored = false;
	/** Faza 35: the track the statistics heard about last, and when. */
	#beatKey: string | null = null;
	#beatAt = 0;
	#beatTime = 0;

	get index(): number {
		return this.order[this.at] ?? -1;
	}
	get current(): QueueItem | null {
		return this.items[this.index] ?? null;
	}
	get active(): boolean {
		return this.items.length > 0;
	}
	get duration(): number {
		return this.current?.duration ?? 0;
	}
	/** Book time (audiobooks) or track time. */
	get position(): number {
		return (this.current?.offset ?? 0) + this.time;
	}
	get bookDuration(): number {
		return this.book?.book.duration_seconds ?? 0;
	}
	get chapterIndex(): number {
		return this.book ? chapterAt(this.book.chapters, this.position) : -1;
	}
	/** The queue in play order. */
	get upNext(): { item: QueueItem; at: number }[] {
		return this.order.map((i, at) => ({ item: this.items[i], at }));
	}

	#el(): HTMLAudioElement {
		return this.#audios[this.#active];
	}

	#ensure() {
		if (this.#audios.length > 0 || typeof Audio === 'undefined') return;
		for (let n = 0; n < 2; n++) {
			const el = new Audio();
			el.preload = 'auto';
			el.addEventListener('timeupdate', () => el === this.#el() && this.#onTime());
			el.addEventListener(
				'play',
				() => el === this.#el() && ((this.playing = true), this.#session(), this.#beat(true))
			);
			el.addEventListener('pause', () => {
				if (el !== this.#el()) return;
				this.playing = false;
				this.#saveBook(true);
				this.#session();
				this.#beat(false);
			});
			el.addEventListener('waiting', () => el === this.#el() && (this.loading = true));
			el.addEventListener(
				'playing',
				() => el === this.#el() && ((this.loading = false), (this.failed = false))
			);
			el.addEventListener('ended', () => el === this.#el() && this.#ended());
			el.addEventListener('error', () => {
				if (el !== this.#el() || !el.getAttribute('src')) return;
				this.failed = true;
				this.loading = false;
				this.playing = false;
			});
			this.#audios.push(el);
		}
		this.#applyVolume();
		this.#mediaSession();
		try {
			const skips = JSON.parse(storage()?.getItem(SKIP_KEY) ?? 'null') as {
				back?: number;
				forward?: number;
			} | null;
			if (skips?.back) this.skipBack = skips.back;
			if (skips?.forward) this.skipForward = skips.forward;
		} catch {
			/* defaults */
		}
		if (typeof window !== 'undefined') {
			window.addEventListener('pagehide', () => {
				this.#endBeat(true);
				this.#saveBook(true, true);
				this.#persist();
			});
		}
	}

	#url(item: QueueItem, start: number): string {
		if (this.mode === 'book') return fileStream(item.key, this.#token, item.native ? 0 : start);
		return streamUrl(item.key, this.#token, item.native ? 0 : start);
	}

	/** Loads the current item into the active element from `start`. */
	#load(start: number, autoplay: boolean) {
		this.#ensure();
		const item = this.current;
		if (!item) return;
		if (this.#beatKey && this.#beatKey !== item.key) this.#endBeat();
		const el = this.#el();
		this.failed = false;
		this.#startOffset = item.native ? 0 : start;
		this.time = start;
		// Faza 31: a paused element (a restored queue) only reads the
		// header; it downloads when it plays. The other element lets go of
		// a next item that is no longer next.
		el.preload = autoplay ? 'auto' : 'metadata';
		this.#dropPreload();
		el.src = this.#url(item, start);
		el.playbackRate = this.mode === 'book' ? this.speed : 1;
		if (item.native && start > 0) {
			const seek = () => {
				el.currentTime = start;
				el.removeEventListener('loadedmetadata', seek);
			};
			el.addEventListener('loadedmetadata', seek);
		}
		if (autoplay) void el.play().catch(() => (this.playing = false));
		this.#session();
		this.#persist();
	}

	#onTime() {
		const el = this.#el();
		this.time = this.#startOffset + el.currentTime;
		const item = this.current;
		if (!item) return;
		if (this.sleep?.kind === 'minutes' && Date.now() >= this.sleep.until) {
			this.sleep = null;
			this.pause();
		}
		if (this.sleep?.kind === 'chapter' && this.chapterIndex > this.sleep.chapter) {
			this.sleep = null;
			this.pause();
		}
		if (this.mode === 'book' && Date.now() - this.#lastSave > 15_000) this.#saveBook(false);
		if (this.mode === 'music') {
			this.#beatTime = this.time;
			if (this.playing && Date.now() - this.#beatAt > BEAT_INTERVAL_MS) this.#beat(true);
		}
		// Load the next item in the other element shortly before the end.
		const left = (item.duration || el.duration || 0) - this.time;
		if (left > 0 && left < 20) this.#preload();
		if ('mediaSession' in navigator && Number.isFinite(item.duration) && item.duration > 0) {
			try {
				navigator.mediaSession.setPositionState({
					duration: item.duration,
					position: Math.min(this.time, item.duration),
					playbackRate: el.playbackRate
				});
			} catch {
				/* not supported */
			}
		}
	}

	#nextAt(auto: boolean): number | null {
		return nextPosition(
			this.at,
			this.order.length,
			this.mode === 'book' ? 'off' : this.repeat,
			auto
		);
	}

	#preload() {
		const next = this.#nextAt(true);
		if (next === null || next === this.at) return;
		const item = this.items[this.order[next]];
		if (!item || this.#preloadedKey === item.key) return;
		const other = this.#audios[1 - this.#active];
		other.preload = 'auto';
		other.src = this.#url(item, 0);
		other.playbackRate = this.mode === 'book' ? this.speed : 1;
		other.load();
		this.#preloadedKey = item.key;
	}

	/**
	 * Faza 31: an element that is not going to play next gives its download
	 * back. `removeAttribute('src')` alone keeps the old resource (and its
	 * connection) until the element is garbage; `load()` ends it. A
	 * finished part, a skipped preload and a cleared queue all go this way,
	 * so the bar never holds more than the playing file and the next one.
	 */
	#release(el: HTMLAudioElement | undefined) {
		if (!el || !el.getAttribute('src')) return;
		el.removeAttribute('src');
		el.load();
	}

	#dropPreload() {
		if (this.#audios.length < 2) return;
		this.#release(this.#audios[1 - this.#active]);
		this.#preloadedKey = null;
	}

	/** For tests: what the two elements are loading. */
	get loadingSources(): string[] {
		return this.#audios.map((el) => el.getAttribute('src') ?? '').filter(Boolean);
	}

	#ended() {
		this.#endBeat();
		const next = this.#nextAt(true);
		if (next === null) {
			this.playing = false;
			if (this.mode === 'book' && this.book) {
				void saveProgress(this.#token, this.book.book.id, this.bookDuration, {
					finished: true
				}).catch(() => undefined);
				this.book.book.finished = true;
			}
			return;
		}
		const item = this.items[this.order[next]];
		this.at = next;
		if (this.#preloadedKey === item.key) {
			const finished = this.#el();
			this.#active = 1 - this.#active;
			this.#release(finished);
			this.#startOffset = 0;
			this.time = 0;
			this.#preloadedKey = null;
			void this.#el()
				.play()
				.catch(() => (this.playing = false));
			this.#session();
			this.#persist();
		} else {
			this.#load(0, true);
		}
	}

	// Music ------------------------------------------------------------------

	playTracks(tracks: Track[], start = 0) {
		if (tracks.length === 0) return;
		this.#token = getSessionCookieClientSide() ?? '';
		this.#leaveBook();
		this.mode = 'music';
		this.items = tracks.map(fromTrack);
		const first = Math.min(Math.max(start, 0), tracks.length - 1);
		this.order = this.shuffle ? shuffledOrder(tracks.length, first) : [...tracks.keys()];
		this.at = this.shuffle ? 0 : first;
		this.#load(0, true);
	}

	/** Adds tracks after the current one (`next`) or at the end. */
	enqueue(tracks: Track[], next = false) {
		if (tracks.length === 0) return;
		if (!this.active || this.mode === 'book') return this.playTracks(tracks);
		const base = this.items.length;
		this.items = [...this.items, ...tracks.map(fromTrack)];
		const added = tracks.map((_, i) => base + i);
		this.order = next
			? [...this.order.slice(0, this.at + 1), ...added, ...this.order.slice(this.at + 1)]
			: [...this.order, ...added];
		this.#dropPreload();
		this.#persist();
	}

	removeAt(at: number) {
		if (at === this.at) {
			if (this.order.length === 1) return this.clear();
			const rest = this.order.filter((_, i) => i !== at);
			this.order = rest;
			this.at = Math.min(at, rest.length - 1);
			this.#load(0, this.playing);
			return;
		}
		this.order = this.order.filter((_, i) => i !== at);
		if (at < this.at) this.at -= 1;
		this.#dropPreload();
		this.#persist();
	}

	move(from: number, to: number) {
		this.order = moveItem(this.order, from, to);
		this.at = followMove(this.at, from, to);
		this.#dropPreload();
		this.#persist();
	}

	jumpTo(at: number) {
		if (at < 0 || at >= this.order.length) return;
		this.at = at;
		this.#load(0, true);
	}

	toggleShuffle() {
		this.shuffle = !this.shuffle;
		if (this.mode !== 'music' || this.items.length === 0) return;
		const current = this.index;
		this.order = this.shuffle ? shuffledOrder(this.items.length, current) : [...this.items.keys()];
		this.at = this.order.indexOf(current);
		this.#dropPreload();
		this.#persist();
	}

	cycleRepeat() {
		this.repeat = this.repeat === 'off' ? 'all' : this.repeat === 'all' ? 'one' : 'off';
		this.#persist();
	}

	markLiked(key: string, liked: boolean) {
		this.items = this.items.map((i) => (i.key === key ? { ...i, liked } : i));
	}

	// Shared controls ------------------------------------------------------------

	toggle() {
		if (!this.current) return;
		const el = this.#el();
		if (!el?.getAttribute('src')) return this.#load(this.time, true);
		el.preload = 'auto';
		if (el.paused) void el.play().catch(() => (this.playing = false));
		else el.pause();
	}

	pause() {
		this.#el()?.pause();
	}

	next() {
		const next = nextPosition(
			this.at,
			this.order.length,
			this.repeat === 'one' ? 'all' : this.repeat,
			false
		);
		if (next === null) return;
		this.at = next;
		this.#load(0, true);
	}

	previous() {
		if (this.mode === 'book') return this.previousChapter();
		if (this.time > 3) return this.seek(0);
		this.at = previousPosition(this.at, this.order.length, this.repeat);
		this.#load(0, true);
	}

	/** Seeks inside the current item. */
	seek(seconds: number) {
		const item = this.current;
		if (!item) return;
		const target = Math.max(
			0,
			Math.min(seconds, item.duration > 0 ? item.duration - 0.25 : seconds)
		);
		const el = this.#el();
		if (item.native && el.getAttribute('src')) {
			el.currentTime = target;
			this.time = target;
		} else {
			this.#load(target, !el.paused || this.playing);
		}
		this.#saveBook(false);
	}

	setVolume(value: number) {
		this.volume = Math.max(0, Math.min(1, value));
		this.muted = this.volume === 0;
		this.#applyVolume();
		this.#persist();
	}

	toggleMute() {
		this.muted = !this.muted;
		this.#applyVolume();
	}

	#applyVolume() {
		for (const el of this.#audios) {
			el.volume = this.volume;
			el.muted = this.muted;
		}
	}

	clear() {
		this.#endBeat();
		this.#saveBook(true);
		for (const el of this.#audios) {
			el.pause();
			el.removeAttribute('src');
			el.load();
		}
		this.items = [];
		this.order = [];
		this.at = 0;
		this.time = 0;
		this.book = null;
		this.sleep = null;
		this.playing = false;
		this.mode = 'music';
		storage()?.removeItem(STORAGE_KEY);
		if ('mediaSession' in navigator) navigator.mediaSession.metadata = null;
	}

	// Audiobooks ---------------------------------------------------------------

	/** Plays a book from `at` seconds (default: the saved position). */
	playBook(detail: BookDetail, at?: number, autoplay = true) {
		this.#token = getSessionCookieClientSide() ?? '';
		if (this.book && this.book.book.id !== detail.book.id) this.#saveBook(true);
		this.mode = 'book';
		this.book = detail;
		this.speed = detail.book.speed ?? this.speed ?? 1;
		this.items = detail.files.map((f) => ({
			key: f.id,
			title: detail.book.title,
			subtitle: detail.book.author ?? '',
			albumId: null,
			albumTitle: null,
			artistId: null,
			duration: f.duration_seconds,
			native: f.native,
			offset: f.offset_seconds,
			liked: false,
			hasLyrics: false
		}));
		this.order = [...this.items.keys()];
		const start = at ?? (detail.book.finished ? 0 : (detail.book.position_seconds ?? 0));
		const { index, inner } = locate(detail.files, start);
		this.at = Math.max(0, index);
		this.#load(inner, autoplay);
	}

	/** Seeks in book time. */
	seekBook(seconds: number) {
		if (!this.book) return;
		const target = Math.max(0, Math.min(seconds, this.bookDuration));
		const { index, inner } = locate(this.book.files, target);
		if (index === this.at) return this.seek(inner);
		this.at = index;
		this.#load(inner, this.playing);
		this.#saveBook(false);
	}

	skip(delta: number) {
		if (this.mode === 'book') this.seekBook(this.position + delta);
		else this.seek(this.time + delta);
	}

	setSkips(back: number, forward: number) {
		this.skipBack = back;
		this.skipForward = forward;
		try {
			storage()?.setItem(SKIP_KEY, JSON.stringify({ back, forward }));
		} catch {
			/* not saved */
		}
	}

	setSpeed(speed: number) {
		this.speed = Math.max(0.5, Math.min(3, speed));
		for (const el of this.#audios) el.playbackRate = this.speed;
		if (this.book)
			void saveProgress(this.#token, this.book.book.id, this.position, { speed: this.speed }).catch(
				() => undefined
			);
	}

	/** `minutes`, `'chapter'` (end of the current chapter) or null (off). */
	setSleep(value: number | 'chapter' | null) {
		if (value === null) this.sleep = null;
		else if (value === 'chapter')
			this.sleep = { kind: 'chapter', chapter: Math.max(0, this.chapterIndex) };
		else this.sleep = { kind: 'minutes', until: Date.now() + value * 60_000 };
	}

	nextChapter() {
		const chapters = this.book?.chapters ?? [];
		const next = chapters[this.chapterIndex + 1];
		if (next) this.seekBook(next.start_seconds);
	}

	previousChapter() {
		const chapters = this.book?.chapters ?? [];
		const i = this.chapterIndex;
		if (i < 0) return this.seekBook(0);
		const start = chapters[i].start_seconds;
		this.seekBook(this.position - start > 3 || i === 0 ? start : chapters[i - 1].start_seconds);
	}

	setFinished(finished: boolean) {
		if (!this.book) return;
		this.book.book.finished = finished;
		void saveProgress(
			this.#token,
			this.book.book.id,
			finished ? this.bookDuration : this.position,
			{ finished }
		).catch(() => undefined);
	}

	#saveBook(force: boolean, keepalive = false) {
		if (this.mode !== 'book' || !this.book || !this.#token) return;
		if (!force && Date.now() - this.#lastSave < 2000) return;
		this.#lastSave = Date.now();
		this.book.book.position_seconds = this.position;
		void saveProgress(this.#token, this.book.book.id, this.position, {}, keepalive).catch(
			() => undefined
		);
	}

	#leaveBook() {
		if (this.mode === 'book') this.#saveBook(true);
		this.book = null;
		this.sleep = null;
	}

	// Listening statistics (Faza 35) ---------------------------------------------

	#beat(playing: boolean) {
		const item = this.current;
		if (this.mode !== 'music' || !item || !this.#token) return;
		this.#beatKey = item.key;
		this.#beatAt = Date.now();
		this.#beatTime = this.time;
		void reportListening(this.#token, {
			trackId: item.key,
			position: this.time,
			duration: item.duration,
			playing
		});
	}

	/** The track the statistics know about is over (ended, skipped, page closed). */
	#endBeat(keepalive = false) {
		if (!this.#beatKey || !this.#token) return;
		const item = this.items.find((i) => i.key === this.#beatKey);
		void reportListening(
			this.#token,
			{
				trackId: this.#beatKey,
				position: this.#beatTime,
				duration: item?.duration ?? 0,
				playing: false,
				ended: true
			},
			keepalive
		);
		this.#beatKey = null;
	}

	// Persistence and the OS media controls ----------------------------------

	#persist() {
		const s = storage();
		if (!s) return;
		try {
			if (!this.active) return s.removeItem(STORAGE_KEY);
			const common = { volume: this.volume, shuffle: this.shuffle, repeat: this.repeat };
			if (this.mode === 'book' && this.book)
				s.setItem(
					STORAGE_KEY,
					JSON.stringify({ ...common, mode: 'book', book: this.book.book.id })
				);
			else
				s.setItem(
					STORAGE_KEY,
					JSON.stringify({
						...common,
						mode: 'music',
						ids: this.items.map((i) => i.key).slice(0, 2000),
						order: this.order.slice(0, 2000),
						at: this.at,
						time: Math.floor(this.time)
					})
				);
		} catch {
			/* storage full or blocked: the queue is just not remembered */
		}
	}

	/** Brings back the last queue (paused) after a reload. */
	async restore() {
		if (this.#restored || this.active) return;
		this.#restored = true;
		const token = getSessionCookieClientSide();
		if (!token) return;
		let saved: {
			mode?: string;
			ids?: string[];
			order?: number[];
			at?: number;
			time?: number;
			book?: string;
			volume?: number;
			shuffle?: boolean;
			repeat?: Repeat;
		} | null = null;
		try {
			saved = JSON.parse(storage()?.getItem(STORAGE_KEY) ?? 'null');
		} catch {
			/* unreadable: nothing to restore */
		}
		if (!saved) return;
		this.#token = token;
		this.volume = typeof saved.volume === 'number' ? saved.volume : 1;
		this.shuffle = saved.shuffle === true;
		this.repeat = saved.repeat === 'all' || saved.repeat === 'one' ? saved.repeat : 'off';
		try {
			if (saved.mode === 'book' && saved.book) {
				this.playBook(await fetchBook(token, saved.book), undefined, false);
				return;
			}
			const ids = Array.isArray(saved.ids) ? saved.ids : [];
			if (ids.length === 0) return;
			const tracks = await lookupTracks(token, ids);
			if (tracks.length === 0) return;
			this.mode = 'music';
			this.items = tracks.map(fromTrack);
			const valid =
				Array.isArray(saved.order) &&
				saved.order.length === tracks.length &&
				tracks.length === ids.length;
			this.order = valid ? (saved.order as number[]) : [...tracks.keys()];
			this.at = Math.min(Math.max(saved.at ?? 0, 0), this.order.length - 1);
			this.#load(valid ? (saved.time ?? 0) : 0, false);
		} catch {
			/* the saved queue is gone */
		}
	}

	#artwork(): string | null {
		const item = this.current;
		if (!item || typeof location === 'undefined') return null;
		if (this.mode === 'book' && this.book)
			return this.book.book.has_cover
				? new URL(bookCover(this.book.book.id, this.#token), location.origin).href
				: null;
		return item.albumId ? new URL(coverUrl(item.albumId, this.#token), location.origin).href : null;
	}

	#session() {
		if (typeof navigator === 'undefined' || !('mediaSession' in navigator)) return;
		const item = this.current;
		if (!item) return;
		const art = this.#artwork();
		const chapter = this.book?.chapters[this.chapterIndex]?.title;
		try {
			navigator.mediaSession.metadata = new MediaMetadata({
				title: this.mode === 'book' && chapter ? chapter : item.title,
				artist: this.mode === 'book' ? this.book?.book.title : item.subtitle,
				album: this.mode === 'book' ? (this.book?.book.author ?? '') : (item.albumTitle ?? ''),
				artwork: art ? [{ src: art, sizes: '512x512' }] : []
			});
			navigator.mediaSession.playbackState = this.playing ? 'playing' : 'paused';
		} catch {
			/* not supported */
		}
	}

	#mediaSession() {
		if (typeof navigator === 'undefined' || !('mediaSession' in navigator)) return;
		const set = (action: MediaSessionAction, handler: MediaSessionActionHandler) => {
			try {
				navigator.mediaSession.setActionHandler(action, handler);
			} catch {
				/* action not supported */
			}
		};
		set('play', () => this.toggle());
		set('pause', () => this.pause());
		set('previoustrack', () => this.previous());
		set('nexttrack', () => (this.mode === 'book' ? this.nextChapter() : this.next()));
		set('seekbackward', (d) => this.skip(-(d.seekOffset ?? this.skipBack)));
		set('seekforward', (d) => this.skip(d.seekOffset ?? this.skipForward));
		set('seekto', (d) => d.seekTime !== undefined && this.seek(d.seekTime));
	}
}

export const player = new Player();

/** For cover pictures in the bar. */
export function itemCover(
	item: QueueItem | null,
	book: BookDetail | null,
	token: string
): string | null {
	// Faza 41: a 500 px copy (the bar and the system's media controls).
	if (book) return book.book.has_cover ? withWidth(bookCover(book.book.id, token), 500) : null;
	return item?.albumId
		? withWidth(imageUrl(`/api/music/albums/${item.albumId}/cover`, token), 500)
		: null;
}
