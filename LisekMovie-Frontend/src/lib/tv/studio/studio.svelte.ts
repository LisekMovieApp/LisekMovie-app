/**
 * Faza 30 — the channel studio's pure helpers: the slot clipboard, time
 * shifts, the settings draft with undo/redo, the simple-mode presets and
 * their preview, and the colours of the programme timeline.
 */
import type { SlotInput } from '../api';

export type ClipItem = { slot: SlotInput; label: string };

const CLIP_KEY = 'lisek.tv.clipboard.v1';

/** Copied entries, kept in this tab (sessionStorage) so they can be pasted into another schedule or channel. */
export const slotClipboard = {
	get(): ClipItem[] {
		try {
			return JSON.parse(sessionStorage.getItem(CLIP_KEY) ?? '[]') as ClipItem[];
		} catch {
			return memory;
		}
	},
	set(items: ClipItem[]) {
		memory = items;
		try {
			sessionStorage.setItem(CLIP_KEY, JSON.stringify(items));
		} catch {
			/* kept in memory only */
		}
		version.n++;
	},
	size(): number {
		void version.n;
		return this.get().length;
	}
};
let memory: ClipItem[] = [];
const version = $state({ n: 0 });

/** "23:30" + 45 min = "00:15" (the day wraps). */
export function shiftTime(time: string, minutes: number): string {
	const [h, m] = time.split(':').map(Number);
	const total = (((h * 60 + m + minutes) % 1440) + 1440) % 1440;
	return `${String(Math.floor(total / 60)).padStart(2, '0')}:${String(total % 60).padStart(2, '0')}`;
}

/** Undo/redo over JSON snapshots of a draft (at most `limit` steps). */
export class History<T> {
	past: string[] = [];
	future: string[] = [];
	constructor(private limit = 100) {}
	/** Call before a change with the state as it was. */
	push(state: T) {
		const json = JSON.stringify(state);
		if (this.past[this.past.length - 1] === json) return;
		this.past.push(json);
		if (this.past.length > this.limit) this.past.shift();
		this.future = [];
	}
	undo(current: T): T | null {
		const prev = this.past.pop();
		if (prev === undefined) return null;
		this.future.push(JSON.stringify(current));
		return JSON.parse(prev) as T;
	}
	redo(current: T): T | null {
		const next = this.future.pop();
		if (next === undefined) return null;
		this.past.push(JSON.stringify(current));
		return JSON.parse(next) as T;
	}
	get canUndo() {
		return this.past.length > 0;
	}
	get canRedo() {
		return this.future.length > 0;
	}
}

export const AD_LEVELS = ['none', 'rare', 'normal', 'many'] as const;
export type AdLevel = (typeof AD_LEVELS)[number];

/**
 * The ad fields of an entry for a level: none, after every third
 * programme, after every programme, or after every programme plus a
 * break inside films every 15 minutes.
 */
export function adFields(level: AdLevel, sets: { post: string | null; mid: string | null }): Partial<SlotInput> {
	switch (level) {
		case 'none':
			return { pre_filler_id: null, post_filler_id: null, mid_filler_id: null, mid_mode: 'none', mid_every_minutes: null, post_every: 1 };
		case 'rare':
			return { post_filler_id: sets.post, post_every: 3, mid_filler_id: null, mid_mode: 'none', mid_every_minutes: null };
		case 'normal':
			return { post_filler_id: sets.post, post_every: 1, mid_filler_id: null, mid_mode: 'none', mid_every_minutes: null };
		case 'many':
			return { post_filler_id: sets.post, post_every: 1, mid_filler_id: sets.mid, mid_mode: sets.mid ? 'interval' : 'none', mid_every_minutes: sets.mid ? 15 : null };
	}
}

/** The level a set of entries is closest to (for showing the simple mode). */
export function adLevelOf(slots: SlotInput[]): AdLevel {
	if (slots.length === 0 || slots.every((s) => !s.post_filler_id && !s.mid_filler_id)) return 'none';
	if (slots.some((s) => s.mid_filler_id && (s.mid_mode ?? 'none') !== 'none')) return 'many';
	if (slots.every((s) => (s.post_every ?? 1) >= 3)) return 'rare';
	return 'normal';
}

export interface StudioDraft {
	name: string;
	number: string;
	group_title: string;
	enabled: boolean;
	timezone: string;
	quality: string;
	fallback_filler_id: string | null;
	keep_running: boolean;
	watermark: { enabled: boolean; corner: string; size_pct: number; opacity: number; margin_pct: number; delay_seconds: number; hide_before_end_seconds: number; fade_seconds: number };
	bumpers: {
		next_up_seconds: number;
		next_up_template: string;
		next_up_background: string;
		next_up_color: string;
		next_up_video_id: string | null;
		ident_preset_id: string | null;
		ident_every_minutes: number;
		/** Faza 33: station idents by kind of item. */
		ident_rules?: import('../sets').FillerRule[];
	};
	timeshift_of: string | null;
	timeshift_minutes: number;
	/** Faza 49: everybody, or only `access_users` (administrators always). */
	access_mode: 'all' | 'some';
	access_users: string[];
	/** The channel's age rating; null: none. */
	access_min_age: number | null;
	epg_title: string;
	epg_description: string;
}

export const CHANNEL_PRESETS = ['retro2000', 'cinema', 'series247', 'night'] as const;
export type ChannelPreset = (typeof CHANNEL_PRESETS)[number];

/** What a whole-channel preset sets: settings, the ad level, the idents. */
export function presetChanges(preset: ChannelPreset, identId: string | null): { draft: Partial<StudioDraft>; ads: AdLevel; template: 'series_247' | 'movies_ads' | 'marathon' | 'night' } {
	const wm = (enabled: boolean, opacity = 0.8) => ({ enabled, corner: 'top_right', size_pct: 8, opacity, margin_pct: 3, delay_seconds: 0, hide_before_end_seconds: 0, fade_seconds: 1 });
	switch (preset) {
		case 'retro2000':
			return { ads: 'normal', template: 'series_247', draft: { watermark: wm(true, 0.85), bumpers: bump(6, identId, 30) } };
		case 'cinema':
			return { ads: 'rare', template: 'movies_ads', draft: { watermark: wm(true, 0.6), bumpers: bump(8, identId, 120), quality: '1080p' } };
		case 'series247':
			return { ads: 'normal', template: 'series_247', draft: { watermark: wm(true), bumpers: bump(5, identId, 60) } };
		case 'night':
			return { ads: 'none', template: 'night', draft: { watermark: wm(true, 0.4), bumpers: bump(0, null, 120) } };
	}
}

function bump(seconds: number, identId: string | null, every: number): StudioDraft['bumpers'] {
	return {
		next_up_seconds: seconds,
		next_up_template: 'Zaraz: {title}',
		next_up_background: '#14110A',
		next_up_color: '#CCA04D',
		next_up_video_id: null,
		ident_preset_id: identId,
		ident_every_minutes: every
	};
}

/** The fields a change touches, as (field, before, after), for the preview before applying. */
export function diffDraft(before: StudioDraft, after: StudioDraft): { field: string; from: string; to: string }[] {
	const out: { field: string; from: string; to: string }[] = [];
	const flat = (o: object, prefix = ''): Record<string, string> =>
		Object.entries(o).reduce<Record<string, string>>((acc, [k, v]) => {
			if (v && typeof v === 'object') Object.assign(acc, flat(v, `${prefix}${k}.`));
			else acc[`${prefix}${k}`] = v === null || v === undefined ? '' : String(v);
			return acc;
		}, {});
	const a = flat(before);
	const b = flat(after);
	for (const key of Object.keys(b)) if (a[key] !== b[key]) out.push({ field: key, from: a[key] ?? '', to: b[key] });
	return out;
}

/** Timeline colours per entry kind. */
export const KIND_COLORS: Record<string, string> = {
	content: 'bg-sky-600',
	pre: 'bg-violet-500',
	mid: 'bg-amber-500',
	post: 'bg-amber-500',
	tail: 'bg-neutral-500',
	pad: 'bg-neutral-600',
	next: 'bg-fuchsia-500',
	ident: 'bg-emerald-500'
};

/** Layout of entries on a horizontal axis: left and width in percent. */
export function axis<T extends { starts_at: string; ends_at: string }>(items: T[], from: number, to: number): { item: T; left: number; width: number }[] {
	const span = Math.max(1, to - from);
	return items
		.map((item) => {
			const a = Math.max(from, Date.parse(item.starts_at));
			const b = Math.min(to, Date.parse(item.ends_at));
			return { item, left: ((a - from) / span) * 100, width: (Math.max(0, b - a) / span) * 100 };
		})
		.filter((x) => x.width > 0);
}
