/**
 * Faza 26 — own TV channels: the administrator's API (channels, schedule,
 * fillers, IPTV channels) and the small pieces of logic the pages share
 * (weekday masks, slot defaults, labels, durations).
 */
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';
import { AdminApiError, assertOk } from '$lib/admin/api';

type Schemas = components['schemas'];
export type AdminChannel = Schemas['AdminChannel'];
export type ChannelBody = Schemas['ChannelBody'];
export type Slot = Schemas['Slot'];
export type SlotInput = Schemas['SlotInput'];
export type SourceHit = Schemas['SourceHit'];
export type FillerFolder = Schemas['FillerFolder'];
export type FillerFile = Schemas['FillerFileRow'];
export type FillerPreset = Schemas['FillerPresetRow'];
export type PlayoutEntry = Schemas['PlayoutEntry'];
export type RebuildResult = Schemas['RebuildResult'];
export type AdminLiveChannel = Schemas['AdminLiveChannel'];
export type ChannelSettings = Schemas['ChannelSettings'];
export type Schedule = Schemas['Schedule'];
export type ScheduleInput = Schemas['ScheduleInput'];
export type ScheduleIssue = Schemas['ScheduleIssue'];
export type WeekPlan = Schemas['WeekPlan'];
export type Watermark = Schemas['Watermark'];
export type FillerFileSettings = Schemas['FillerFileSettings'];
export type TvFilter = Schemas['TvFilter'];
export type FilterPreview = Schemas['FilterPreview'];
export type Bumpers = Schemas['Bumpers'];
export type SlotProgress = Schemas['SlotProgress'];
export type ChannelExport = Schemas['ChannelExport'];
export type ImportResult = Schemas['ImportResult'];

export const ENDPOINTS = {
	channels: '/api/admin/tv/channels',
	schedules: '/api/admin/tv/schedules',
	order: '/api/admin/tv/channels/order',
	sources: '/api/admin/tv/sources',
	folders: '/api/admin/tv/fillers/folders',
	presets: '/api/admin/tv/fillers/presets',
	files: '/api/admin/tv/fillers/files',
	filters: '/api/admin/tv/filters',
	slots: '/api/admin/tv/slots',
	liveSources: '/api/admin/livetv',
	viewerChannels: '/api/tv/channels',
	viewerGuide: '/api/tv/guide'
} as const;

export const QUALITIES = ['480p', '720p', '1080p'] as const;
export const SLOT_MODES = ['one', 'multiple', 'duration', 'flood'] as const;
export const PLAY_ORDERS = ['chronological', 'season_episode', 'shuffle', 'random'] as const;
export const TAIL_MODES = ['offline', 'filler', 'overrun'] as const;
export const START_MODES = ['strict', 'flexible'] as const;
export const SOURCE_KINDS = ['library', 'series', 'movie', 'collection', 'filter'] as const;
export const FILLER_KINDS = ['pre', 'mid', 'post', 'tail', 'fallback', 'ident'] as const;
export const FILLER_MODES = ['count', 'duration', 'pad', 'block'] as const;
export const FILLER_CATEGORIES = ['ad', 'promo', 'ident', 'signoff'] as const;
export const PICK_MODES = ['shuffle', 'weighted', 'sequential'] as const;
export const MID_MODES = ['none', 'interval', 'chapters'] as const;
export const MAX_SLOTS = 200;

/** Monday = bit 0 … Sunday = bit 6, as the server stores them. */
export const WEEKDAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] as const;
export const ALL_DAYS = 127;

export function dayOn(mask: number, day: number): boolean {
	return (mask & (1 << day)) !== 0;
}

export function toggleDay(mask: number, day: number): number {
	return mask ^ (1 << day);
}

/** The days as a short key: all, weekdays, weekend, or null for a custom mix. */
export function daysPreset(mask: number): 'all' | 'weekdays' | 'weekend' | null {
	if (mask === ALL_DAYS) return 'all';
	if (mask === 0b0011111) return 'weekdays';
	if (mask === 0b1100000) return 'weekend';
	return null;
}

export async function request<T>(
	token: string,
	path: string,
	method = 'GET',
	body?: unknown
): Promise<T> {
	const response = await fetch(path, {
		method,
		cache: 'no-store',
		headers: {
			...buildAuthHeader(token),
			...(body === undefined ? {} : { 'Content-Type': 'application/json' })
		},
		body: body === undefined ? undefined : JSON.stringify(body)
	});
	await assertOk(response);
	if (response.status === 204) return undefined as T;
	return (await response.json()) as T;
}

export const errorCode = (error: unknown): string | null =>
	error instanceof AdminApiError ? error.code : null;

// ---- Channels ----------------------------------------------------------------------

export const fetchChannels = (token: string) => request<AdminChannel[]>(token, ENDPOINTS.channels);

export const createChannel = (token: string, body: ChannelBody) =>
	request<AdminChannel>(token, ENDPOINTS.channels, 'POST', body);

export const updateChannel = (token: string, id: string, body: ChannelBody) =>
	request<AdminChannel>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}`, 'PUT', body);

export const deleteChannel = (token: string, id: string) =>
	request<void>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}`, 'DELETE');

export const reorderChannels = (token: string, ids: string[]) =>
	request<void>(token, ENDPOINTS.order, 'PUT', { ids });

export async function uploadLogo(token: string, id: string, file: Blob): Promise<void> {
	const response = await fetch(`${ENDPOINTS.channels}/${encodeURIComponent(id)}/logo`, {
		method: 'POST',
		headers: { ...buildAuthHeader(token), 'Content-Type': file.type || 'application/octet-stream' },
		body: file
	});
	await assertOk(response);
}

export const deleteLogo = (token: string, id: string) =>
	request<void>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}/logo`, 'DELETE');

/** A channel's logo for `<img>` (Faza 37: authenticated by the session cookie). */
export const logoUrl = (id: string, _token?: string | null, version = 0) =>
	`${ENDPOINTS.viewerChannels}/${encodeURIComponent(id)}/logo?v=${version}`;

// ---- Logo on screen (watermark), Faza 27 ---------------------------------------------

export const WATERMARK_CORNERS = ['top_left', 'top_right', 'bottom_left', 'bottom_right'] as const;

export const blankWatermark = (): Watermark => ({
	enabled: false,
	corner: 'top_right',
	margin_pct: 3,
	size_pct: 12,
	opacity: 0.8,
	delay_seconds: 0,
	hide_before_end_seconds: 0,
	fade_seconds: 1
});

export const setWatermark = (token: string, id: string, watermark: Watermark) =>
	request<AdminChannel>(
		token,
		`${ENDPOINTS.channels}/${encodeURIComponent(id)}/watermark`,
		'PUT',
		watermark
	);

/**
 * Where the logo sits on a 16:9 mock-up, as CSS percentages of the
 * mock-up: the margin is a share of the width on both edges, like the
 * server draws it.
 */
export function watermarkBox(w: Pick<Watermark, 'corner' | 'margin_pct' | 'size_pct' | 'opacity'>) {
	const horizontal = `${w.margin_pct}%`;
	const vertical = `${+((w.margin_pct * 16) / 9).toFixed(3)}%`;
	return {
		left: w.corner.endsWith('left') ? horizontal : null,
		right: w.corner.endsWith('right') ? horizontal : null,
		top: w.corner.startsWith('top') ? vertical : null,
		bottom: w.corner.startsWith('bottom') ? vertical : null,
		width: `${w.size_pct}%`,
		opacity: String(w.opacity)
	};
}

/** Why the watermark settings cannot be saved (a message key), or null. */
export function watermarkProblem(w: Watermark): string | null {
	if (!(WATERMARK_CORNERS as readonly string[]).includes(w.corner)) return 'tv_admin.wm_problem';
	const ok =
		w.margin_pct >= 0 &&
		w.margin_pct <= 20 &&
		w.size_pct >= 2 &&
		w.size_pct <= 40 &&
		w.opacity >= 0.05 &&
		w.opacity <= 1 &&
		Number.isInteger(w.delay_seconds) &&
		w.delay_seconds >= 0 &&
		w.delay_seconds <= 600 &&
		Number.isInteger(w.hide_before_end_seconds) &&
		w.hide_before_end_seconds >= 0 &&
		w.hide_before_end_seconds <= 600 &&
		w.fade_seconds >= 0 &&
		w.fade_seconds <= 10;
	return ok ? null : 'tv_admin.wm_problem';
}

// ---- Schedule ----------------------------------------------------------------------

export const fetchSlots = (token: string, id: string) =>
	request<Slot[]>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}/slots`);

export const saveSlots = (token: string, id: string, slots: SlotInput[]) =>
	request<Slot[]>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}/slots`, 'PUT', slots);

export const copySchedule = (token: string, id: string, from: string) =>
	request<Slot[]>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}/copy-schedule`, 'POST', {
		from_channel_id: from
	});

// ---- Schedules (ramówki), Faza 27 ------------------------------------------------------

const channelPath = (id: string) => `${ENDPOINTS.channels}/${encodeURIComponent(id)}`;
const schedulePath = (id: string) => `${ENDPOINTS.schedules}/${encodeURIComponent(id)}`;

export const fetchSchedules = (token: string, channelId: string) =>
	request<Schedule[]>(token, `${channelPath(channelId)}/schedules`);

export const createSchedule = (token: string, channelId: string, input: ScheduleInput) =>
	request<Schedule>(token, `${channelPath(channelId)}/schedules`, 'POST', input);

export const updateSchedule = (token: string, id: string, input: ScheduleInput) =>
	request<Schedule>(token, schedulePath(id), 'PUT', input);

export const deleteSchedule = (token: string, id: string) =>
	request<void>(token, schedulePath(id), 'DELETE');

export const reorderSchedules = (token: string, channelId: string, ids: string[]) =>
	request<void>(token, `${channelPath(channelId)}/schedules/order`, 'PUT', { ids });

export const fetchScheduleSlots = (token: string, id: string) =>
	request<Slot[]>(token, `${schedulePath(id)}/slots`);

export const saveScheduleSlots = (token: string, id: string, slots: SlotInput[]) =>
	request<Slot[]>(token, `${schedulePath(id)}/slots`, 'PUT', slots);

export const duplicateSchedule = (token: string, id: string, channelId: string, name: string) =>
	request<Schedule>(token, `${schedulePath(id)}/copy`, 'POST', { channel_id: channelId, name });

export const fetchWeek = (token: string, channelId: string, days = 14) =>
	request<WeekPlan>(token, `${channelPath(channelId)}/week?days=${days}`);

export const fetchDay = (token: string, channelId: string, date: string) =>
	request<PlayoutEntry[]>(token, `${channelPath(channelId)}/day?date=${encodeURIComponent(date)}`);

/** Colours offered for a new schedule (the first is Lisek's gold). */
export const SCHEDULE_COLORS = [
	'#CCA04D',
	'#3B82F6',
	'#22C55E',
	'#EF4444',
	'#A855F7',
	'#F97316',
	'#14B8A6',
	'#EC4899'
];

/** A new schedule: the next colour, no days picked yet (the admin chooses). */
export function blankSchedule(existing: Pick<Schedule, 'color'>[], name: string): ScheduleInput {
	const used = new Set(existing.map((s) => s.color.toUpperCase()));
	const color =
		SCHEDULE_COLORS.find((c) => !used.has(c)) ??
		SCHEDULE_COLORS[existing.length % SCHEDULE_COLORS.length];
	return {
		name,
		color,
		days_of_week: ALL_DAYS,
		priority: 0,
		date_from: null,
		date_to: null,
		enabled: true
	};
}

export function scheduleInput(s: Schedule): ScheduleInput {
	return {
		name: s.name,
		color: s.color,
		days_of_week: s.days_of_week,
		priority: s.priority,
		date_from: s.date_from ?? null,
		date_to: s.date_to ?? null,
		enabled: s.enabled
	};
}

/** Why a schedule's settings cannot be saved (a message key), or null. */
export function scheduleProblem(input: ScheduleInput, isDefault: boolean): string | null {
	const name = input.name.trim();
	if (name.length < 1 || name.length > 60) return 'tv_admin.problem_schedule_name';
	if (!/^#[0-9a-fA-F]{6}$/.test(input.color)) return 'tv_admin.problem_color';
	if (!Number.isInteger(input.priority) || input.priority < -100 || input.priority > 100)
		return 'tv_admin.problem_priority';
	if (isDefault) return null;
	if (input.days_of_week < 1 || input.days_of_week > ALL_DAYS) return 'tv_admin.problem_days';
	const from = input.date_from ?? null;
	const to = input.date_to ?? null;
	if ((from === null) !== (to === null)) return 'tv_admin.problem_dates';
	if (from && to) {
		if (from > to) return 'tv_admin.problem_dates';
		if ((Date.parse(to) - Date.parse(from)) / 86_400_000 > 366) return 'tv_admin.problem_dates';
	}
	return null;
}

/** The weekday (0 = Monday) of a `YYYY-MM-DD` date. */
export function weekdayOf(date: string): number {
	const day = new Date(`${date}T12:00:00Z`).getUTCDay();
	return (day + 6) % 7;
}

/** The weekday indexes of a mask, Monday first. */
export const daysOf = (mask: number): number[] =>
	WEEKDAYS.map((_, d) => d).filter((d) => dayOn(mask, d));

/** Today in a time zone, `YYYY-MM-DD`. */
export function todayIn(timezone: string, now = new Date()): string {
	try {
		return new Intl.DateTimeFormat('en-CA', {
			timeZone: timezone,
			year: 'numeric',
			month: '2-digit',
			day: '2-digit'
		}).format(now);
	} catch {
		return now.toISOString().slice(0, 10);
	}
}

export const searchSources = (token: string, query: string) =>
	request<SourceHit[]>(token, `${ENDPOINTS.sources}?q=${encodeURIComponent(query)}`);

export const rebuildChannel = (token: string, id: string, mode: 'continue' | 'refresh' | 'reset') =>
	request<RebuildResult>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}/rebuild`, 'POST', {
		mode
	});

export const previewChannel = (token: string, id: string, hours: number) =>
	request<PlayoutEntry[]>(
		token,
		`${ENDPOINTS.channels}/${encodeURIComponent(id)}/preview?hours=${hours}`
	);

/** A new slot for a found source: plays it in order, one item at a time. */
export function newSlot(source: Pick<SourceHit, 'id' | 'kind'>): SlotInput {
	const series = source.kind === 'series' || source.kind === 'collection';
	return {
		start_time: null,
		start_mode: 'strict',
		days_of_week: ALL_DAYS,
		source_kind: source.kind,
		source_id: source.id,
		play_order: series ? 'season_episode' : 'shuffle',
		mode: source.kind === 'movie' ? 'one' : 'multiple',
		count: source.kind === 'movie' ? null : 1,
		duration_minutes: null,
		tail_mode: 'offline',
		pre_filler_id: null,
		mid_filler_id: null,
		post_filler_id: null,
		tail_filler_id: null,
		title_override: null,
		in_guide: true,
		mid_mode: 'none',
		mid_every_minutes: null,
		post_every: 1,
		filler_rules: []
	};
}

/** A slot as the editor sends it back (the server's extras dropped). */
export function toInput(slot: Slot | SlotInput): SlotInput {
	const { source_kind, source_id } = slot;
	return {
		start_time: slot.start_time ?? null,
		start_mode: slot.start_mode,
		days_of_week: slot.days_of_week,
		source_kind,
		source_id,
		play_order: slot.play_order,
		mode: slot.mode,
		count: slot.count ?? null,
		duration_minutes: slot.duration_minutes ?? null,
		tail_mode: slot.tail_mode,
		pre_filler_id: slot.pre_filler_id ?? null,
		mid_filler_id: slot.mid_filler_id ?? null,
		post_filler_id: slot.post_filler_id ?? null,
		tail_filler_id: slot.tail_filler_id ?? null,
		title_override: slot.title_override ?? null,
		in_guide: slot.in_guide,
		mid_mode: slot.mid_mode ?? 'none',
		mid_every_minutes: slot.mid_every_minutes ?? null,
		post_every: slot.post_every ?? 1,
		// Faza 33: the rules by programme kind travel with the slot.
		filler_rules: slot.filler_rules ?? []
	};
}

/** Why a slot cannot be saved yet (a message key), or null. */
export function slotProblem(slot: SlotInput): string | null {
	if (slot.start_time && !/^([01]\d|2[0-3]):[0-5]\d$/.test(slot.start_time))
		return 'tv_admin.problem_time';
	if (slot.days_of_week < 1 || slot.days_of_week > ALL_DAYS) return 'tv_admin.problem_days';
	if (slot.mode === 'multiple' && !(slot.count && slot.count >= 1 && slot.count <= 100))
		return 'tv_admin.problem_count';
	if (
		slot.mode === 'duration' &&
		!(slot.duration_minutes && slot.duration_minutes >= 1 && slot.duration_minutes <= 1440)
	)
		return 'tv_admin.problem_duration';
	if (
		slot.mid_mode === 'interval' &&
		!(slot.mid_every_minutes && slot.mid_every_minutes >= 5 && slot.mid_every_minutes <= 240)
	)
		return 'tv_admin.problem_mid_every';
	const every = slot.post_every ?? 1;
	if (!Number.isInteger(every) || every < 1 || every > 20) return 'tv_admin.problem_post_every';
	return null;
}

/** Fields that do not apply to a mode are cleared (the server does the same). */
export function normalizeMode(slot: SlotInput): SlotInput {
	if (slot.mode === 'multiple') return { ...slot, duration_minutes: null, count: slot.count ?? 1 };
	if (slot.mode === 'duration')
		return { ...slot, count: null, duration_minutes: slot.duration_minutes ?? 60 };
	return { ...slot, count: null, duration_minutes: null };
}

export function moveItem<T>(list: T[], from: number, to: number): T[] {
	if (from === to || from < 0 || to < 0 || from >= list.length || to >= list.length) return list;
	const copy = [...list];
	const [item] = copy.splice(from, 1);
	copy.splice(to, 0, item);
	return copy;
}

/** The browser's time zone, when it is one the server knows. */
export function browserTimezone(): string {
	try {
		return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
	} catch {
		return 'UTC';
	}
}

export function timezones(): string[] {
	try {
		const list = (
			Intl as unknown as { supportedValuesOf?: (k: string) => string[] }
		).supportedValuesOf?.('timeZone');
		if (list?.length) return list.includes('UTC') ? list : ['UTC', ...list];
	} catch {
		// An older browser: the common ones below.
	}
	return ['UTC', 'Europe/Warsaw', 'Europe/London', 'Europe/Berlin', 'America/New_York'];
}

/** `1:05:30` / `5:30` from milliseconds. */
export function formatLength(ms: number): string {
	const total = Math.max(0, Math.round(ms / 1000));
	const h = Math.floor(total / 3600);
	const m = Math.floor((total % 3600) / 60);
	const s = total % 60;
	const two = (n: number) => String(n).padStart(2, '0');
	return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

/** What a preview entry shows on its row: kind badge key + length. */
export const entryLength = (e: Pick<PlayoutEntry, 'starts_at' | 'ends_at'>) =>
	Date.parse(e.ends_at) - Date.parse(e.starts_at);

// ---- Fillers -----------------------------------------------------------------------

export const fetchFolders = (token: string) => request<FillerFolder[]>(token, ENDPOINTS.folders);

export const addFolder = (token: string, path: string) =>
	request<FillerFolder>(token, ENDPOINTS.folders, 'POST', { path });

export const setFolderEnabled = (token: string, id: string, enabled: boolean, category?: string) =>
	request<void>(
		token,
		`${ENDPOINTS.folders}/${encodeURIComponent(id)}`,
		'PUT',
		category ? { enabled, category } : { enabled }
	);

export const fetchAllFiles = (token: string) => request<FillerFile[]>(token, ENDPOINTS.files);

export const updateFillerFile = (token: string, id: string, settings: FillerFileSettings) =>
	request<FillerFile>(token, `${ENDPOINTS.files}/${encodeURIComponent(id)}`, 'PUT', settings);

/** An ad's weight and campaign as the form edits them. */
export function fileSettings(file: FillerFile): FillerFileSettings {
	return {
		weight: file.weight,
		campaign_from: file.campaign_from ?? null,
		campaign_to: file.campaign_to ?? null,
		campaign_days: file.campaign_days,
		campaign_time_from: file.campaign_time_from ?? null,
		campaign_time_to: file.campaign_time_to ?? null
	};
}

/** Whether an ad has any campaign limit (dates, days or hours). */
export const hasCampaign = (f: FillerFileSettings) =>
	!!(f.campaign_from || f.campaign_to || f.campaign_time_from || f.campaign_time_to) ||
	f.campaign_days !== ALL_DAYS;

export function fileProblem(f: FillerFileSettings): string | null {
	if (!Number.isInteger(f.weight) || f.weight < 1 || f.weight > 100)
		return 'tv_admin.problem_weight';
	if (f.campaign_days < 1 || f.campaign_days > ALL_DAYS) return 'tv_admin.problem_days';
	if (f.campaign_from && f.campaign_to && f.campaign_from > f.campaign_to)
		return 'tv_admin.problem_dates';
	return null;
}

export const deleteFolder = (token: string, id: string) =>
	request<void>(token, `${ENDPOINTS.folders}/${encodeURIComponent(id)}`, 'DELETE');

export const scanFolder = (token: string, id: string) =>
	request<void>(token, `${ENDPOINTS.folders}/${encodeURIComponent(id)}/scan`, 'POST');

export const fetchFolderFiles = (token: string, id: string) =>
	request<FillerFile[]>(token, `${ENDPOINTS.folders}/${encodeURIComponent(id)}/files`);

export const fetchPresets = (token: string) => request<FillerPreset[]>(token, ENDPOINTS.presets);

export const savePreset = (token: string, preset: FillerPreset) =>
	request<FillerPreset>(token, ENDPOINTS.presets, 'POST', preset);

// ---- Faza 30: file states, categories, default sets ------------------------------------

export type FillerProblem = Schemas['FillerProblem'];

export const fetchFolderProblems = (token: string, folderId: string) =>
	request<FillerProblem[]>(
		token,
		`/api/admin/tv/fillers/folders/${encodeURIComponent(folderId)}/problems`
	);

export const setFilesCategory = (token: string, fileIds: string[], category: string | null) =>
	request<{ changed: number }>(token, '/api/admin/tv/fillers/files/category', 'PUT', {
		file_ids: fileIds,
		category
	});

export const createDefaultPresets = (token: string) =>
	request<{ created: FillerPreset[] }>(token, '/api/admin/tv/fillers/presets/defaults', 'POST');

/** Why a file was not indexed, as a translation key. */
export const problemKey = (reason: string) =>
	`tv_admin.problem.${['probe_failed', 'probe_timed_out', 'ffprobe_unavailable', 'too_short', 'too_long'].includes(reason) ? reason : 'probe_failed'}`;

/**
 * What the channel editor says instead of a bare "brak" for a filler
 * picker: no sets of this kind at all, sets without files, or fine.
 */
export function fillerState(
	presets: FillerPreset[],
	folders: FillerFolder[],
	files: FillerFile[],
	kind: string
): 'no_folders' | 'no_files' | 'no_sets' | 'empty_sets' | 'ok' {
	if (folders.length === 0) return 'no_folders';
	if (folders.every((f) => f.file_count === 0)) return 'no_files';
	const pair = kind === 'pre' || kind === 'ident' ? ['pre', 'ident'] : [kind];
	const sets = presets.filter((p) => pair.includes(p.kind));
	if (sets.length === 0) return 'no_sets';
	const usable = sets.some((p) => presetFiles(p, folders, files).length > 0);
	return usable ? 'ok' : 'empty_sets';
}

/**
 * The files a set draws from, as the engine picks them (Faza 33): its
 * folders' files, narrowed to its categories when it has any, and its
 * single files; categories alone take those categories from every folder.
 */
export function presetTakes(
	preset: Pick<FillerPreset, 'folder_ids' | 'categories' | 'file_ids'>,
	file: Pick<FillerFile, 'id' | 'folder_id' | 'effective_category'>
): boolean {
	const folders = preset.folder_ids ?? [];
	const categories = preset.categories ?? [];
	if ((preset.file_ids ?? []).includes(file.id)) return true;
	const categoryOk = categories.length === 0 || categories.includes(file.effective_category);
	if (folders.length > 0) return folders.includes(file.folder_id) && categoryOk;
	return categories.length > 0 && categoryOk;
}

export function presetFiles(
	preset: FillerPreset,
	folders: FillerFolder[],
	files: FillerFile[]
): FillerFile[] {
	const enabled = new Set(folders.filter((f) => f.enabled).map((f) => f.id));
	return files.filter((f) => enabled.has(f.folder_id) && presetTakes(preset, f));
}

export const deletePreset = (token: string, id: string) =>
	request<void>(token, `${ENDPOINTS.presets}/${encodeURIComponent(id)}`, 'DELETE');

/** A preset as the form starts: after the content, one file. */
export function blankPreset(): FillerPreset {
	return {
		name: '',
		kind: 'post',
		mode: 'count',
		count: 1,
		duration_seconds: null,
		pad_minutes: null,
		folder_ids: [],
		pick: 'shuffle',
		min_gap: 1,
		categories: [],
		file_ids: [],
		color: null,
		icon: null,
		description: null,
		content_kind: 'all',
		sort_order: 0
	};
}

/** Faza 33: what a set would play the next `count` times (the engine's own draw). */
export const previewPreset = (token: string, id: string, count = 10) =>
	request<Schemas['PreviewPick'][]>(
		token,
		`${ENDPOINTS.presets}/${encodeURIComponent(id)}/preview?count=${count}`
	);

export function normalizePreset(preset: FillerPreset): FillerPreset {
	if (preset.mode === 'count')
		return { ...preset, count: preset.count ?? 1, duration_seconds: null, pad_minutes: null };
	if (preset.mode === 'duration')
		return {
			...preset,
			count: null,
			duration_seconds: preset.duration_seconds ?? 60,
			pad_minutes: null
		};
	if (preset.mode === 'block')
		return {
			...preset,
			count: null,
			duration_seconds: preset.duration_seconds ?? 180,
			pad_minutes: null
		};
	return { ...preset, count: null, duration_seconds: null, pad_minutes: preset.pad_minutes ?? 30 };
}

// ---- Saved filters (Faza 27) -----------------------------------------------------------

export const fetchFilters = (token: string) => request<TvFilter[]>(token, ENDPOINTS.filters);

export const saveFilter = (token: string, filter: TvFilter) =>
	request<TvFilter>(token, ENDPOINTS.filters, 'POST', filter);

export const deleteFilter = (token: string, id: string) =>
	request<void>(token, `${ENDPOINTS.filters}/${encodeURIComponent(id)}`, 'DELETE');

export const previewFilter = (token: string, id: string) =>
	request<FilterPreview>(token, `${ENDPOINTS.filters}/${encodeURIComponent(id)}/preview`);

export const blankFilter = (): TvFilter => ({
	id: '00000000-0000-0000-0000-000000000000',
	name: '',
	library_ids: [],
	item_types: ['movie', 'episode'],
	genres: [],
	tags: [],
	year_from: null,
	year_to: null,
	min_rating: null
});

/** "Komedia, dramat;  kryminał" as a list of words. */
export const words = (text: string): string[] =>
	text
		.split(/[,;\n]/)
		.map((w) => w.trim())
		.filter((w) => w !== '');

export function filterProblem(f: TvFilter): string | null {
	if (f.name.trim().length < 1 || f.name.trim().length > 100) return 'tv_admin.errors.invalid_name';
	if (f.item_types.length === 0) return 'tv_admin.problem_item_types';
	const year = (y: number | null | undefined) =>
		y === null || y === undefined || (Number.isInteger(y) && y >= 1800 && y <= 2200);
	if (!year(f.year_from) || !year(f.year_to)) return 'tv_admin.problem_years';
	if (f.year_from && f.year_to && f.year_from > f.year_to) return 'tv_admin.problem_years';
	if (
		f.min_rating !== null &&
		f.min_rating !== undefined &&
		(f.min_rating < 0 || f.min_rating > 10)
	)
		return 'tv_admin.problem_rating';
	return null;
}

// ---- Where each slot stopped, cards and idents (Faza 27) --------------------------------

export const fetchProgress = (token: string, scheduleId: string) =>
	request<SlotProgress[]>(
		token,
		`${ENDPOINTS.schedules}/${encodeURIComponent(scheduleId)}/progress`
	);

export const resetProgress = (token: string, slotId: string) =>
	request<void>(token, `${ENDPOINTS.slots}/${encodeURIComponent(slotId)}/reset-progress`, 'POST');

export const setBumpers = (token: string, id: string, bumpers: Bumpers) =>
	request<AdminChannel>(
		token,
		`${ENDPOINTS.channels}/${encodeURIComponent(id)}/bumpers`,
		'PUT',
		bumpers
	);

export const blankBumpers = (): Bumpers => ({
	next_up_seconds: 0,
	next_up_template: 'Zaraz: {title}',
	next_up_background: '#14110A',
	next_up_color: '#CCA04D',
	next_up_video_id: null,
	ident_preset_id: null,
	ident_every_minutes: 60
});

export function bumpersProblem(b: Bumpers): string | null {
	if (!Number.isInteger(b.next_up_seconds) || b.next_up_seconds < 0 || b.next_up_seconds > 30)
		return 'tv_admin.bumpers_problem';
	if (b.next_up_template.trim().length < 1 || b.next_up_template.length > 120)
		return 'tv_admin.bumpers_problem';
	if (!/^#[0-9a-fA-F]{6}$/.test(b.next_up_background) || !/^#[0-9a-fA-F]{6}$/.test(b.next_up_color))
		return 'tv_admin.bumpers_problem';
	if (
		!Number.isInteger(b.ident_every_minutes) ||
		b.ident_every_minutes < 5 ||
		b.ident_every_minutes > 720
	)
		return 'tv_admin.bumpers_problem';
	return null;
}

/** The card's text for a sample title (the preview in the form). */
export const nextUpText = (template: string, title: string, subtitle = '') =>
	template.replaceAll('{title}', title).replaceAll('{subtitle}', subtitle).trim();

// ---- Export, import, time shift, the new-channel wizard (Faza 27) ------------------------

export const exportChannel = (token: string, id: string) =>
	request<ChannelExport>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}/export`);

export const importChannel = (token: string, file: ChannelExport) =>
	request<ImportResult>(token, `${ENDPOINTS.channels}/import`, 'POST', file);

export const setTimeshift = (token: string, id: string, source: string | null, minutes: number) =>
	request<AdminChannel>(token, `${ENDPOINTS.channels}/${encodeURIComponent(id)}/timeshift`, 'PUT', {
		source,
		minutes
	});

/** Faza 49: who may watch a channel (null users: everybody). */
export type ChannelAccess = Schemas['ChannelAccess'];
export const setChannelAccess = (token: string, id: string, access: ChannelAccess) =>
	request<AdminChannel>(
		token,
		`${ENDPOINTS.channels}/${encodeURIComponent(id)}/access`,
		'PUT',
		access
	);

/** Whether accounts with an age limit see no IPTV channels at all. */
export type LiveTvAccess = Schemas['LiveTvAccess'];
export const fetchLiveTvAccess = (token: string) =>
	request<LiveTvAccess>(token, `${ENDPOINTS.liveSources}/access`);
export const saveLiveTvAccess = (token: string, access: LiveTvAccess) =>
	request<LiveTvAccess>(token, `${ENDPOINTS.liveSources}/access`, 'PUT', access);

/** A file name for an exported channel: `kanal-5-lisek-kino.json`. */
export function exportFileName(number: string, name: string): string {
	const slug = name
		.normalize('NFD')
		.replace(/[\u0300-\u036f]/g, '')
		.replace(/ł/g, 'l')
		.replace(/Ł/g, 'L')
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, '-')
		.replace(/^-+|-+$/g, '');
	return `kanal-${number.replace(/[^0-9.]/g, '')}-${slug || 'tv'}.json`;
}

/** A parsed file, if it looks like a Lisek channel export. */
export function parseExport(text: string): ChannelExport | null {
	try {
		const data = JSON.parse(text) as ChannelExport;
		return data && data.format === 'lisek-tv-channel' && Array.isArray(data.schedules)
			? data
			: null;
	} catch {
		return null;
	}
}

export const TEMPLATES = ['series_247', 'movies_ads', 'marathon', 'night'] as const;
export type Template = (typeof TEMPLATES)[number];

/**
 * The slots a wizard template gives a source: a series round the clock,
 * films with ads between them, one series in order (a marathon), or a
 * channel that only broadcasts at night (22:00 for eight hours).
 */
export function templateSlots(
	template: Template,
	source: Pick<SourceHit, 'id' | 'kind'>,
	ads: { post: string | null; mid: string | null }
): SlotInput[] {
	const base = { ...newSlot(source), mode: 'flood', count: null };
	switch (template) {
		case 'series_247':
			return [{ ...base, play_order: 'season_episode', post_filler_id: ads.post }];
		case 'movies_ads':
			return [
				{
					...base,
					play_order: 'shuffle',
					post_filler_id: ads.post,
					mid_filler_id: ads.mid,
					mid_mode: ads.mid ? 'interval' : 'none',
					mid_every_minutes: ads.mid ? 30 : null
				}
			];
		case 'marathon':
			return [{ ...base, play_order: 'chronological', post_filler_id: ads.post }];
		case 'night':
			return [
				{
					...base,
					start_time: '22:00',
					start_mode: 'flexible',
					mode: 'duration',
					duration_minutes: 480,
					tail_mode: 'offline',
					play_order: 'shuffle',
					post_filler_id: ads.post
				}
			];
	}
}

// ---- IPTV channels (Faza 20 sources) -------------------------------------------------

export const fetchLiveChannels = (token: string, libraryId: string) =>
	request<AdminLiveChannel[]>(
		token,
		`${ENDPOINTS.liveSources}/${encodeURIComponent(libraryId)}/channels`
	);

export const saveLiveChannel = (token: string, id: string, settings: ChannelSettings) =>
	request<void>(
		token,
		`${ENDPOINTS.liveSources}/channels/${encodeURIComponent(id)}`,
		'PUT',
		settings
	);

/** A text field as the server wants it: empty means "no override". */
export const blankToNull = (value: string | null | undefined): string | null => {
	const text = (value ?? '').trim();
	return text === '' ? null : text;
};

/** M3U and XMLTV addresses to give an IPTV player (key placeholder when none yet). */
export function iptvLinks(origin: string, key: string | null) {
	const suffix = key ? `?key=${key}` : '';
	return {
		playlist: `${origin}/iptv/channels.m3u${suffix}`,
		guide: `${origin}/iptv/epg.xml${suffix}`
	};
}

// ---- Faza 30: the channel studio ----------------------------------------------------------

export type HealthIssue = Schemas['HealthIssue'];
export type HistoryEntry = Schemas['HistoryEntry'];
export type EpgTemplates = Schemas['EpgTemplates'];
export type Programme = Schemas['Programme'];

const studioPath = (id: string, rest: string) =>
	`${ENDPOINTS.channels}/${encodeURIComponent(id)}/${rest}`;

export function simulateChannel(
	token: string,
	id: string,
	hours: number,
	from?: Date
): Promise<PlayoutEntry[]> {
	const q = new URLSearchParams({ hours: String(hours) });
	if (from) q.set('from', from.toISOString());
	return request<PlayoutEntry[]>(token, studioPath(id, `simulate?${q}`));
}

export const fetchHealth = (token: string, id: string) =>
	request<HealthIssue[]>(token, studioPath(id, 'health'));
export const fetchEpg = (token: string, id: string) =>
	request<EpgTemplates>(token, studioPath(id, 'epg'));
export const saveEpg = (token: string, id: string, t: EpgTemplates) =>
	request<EpgTemplates>(token, studioPath(id, 'epg'), 'PUT', t);
export const previewEpg = (token: string, id: string, t: EpgTemplates) =>
	request<Programme[]>(token, studioPath(id, 'epg/preview'), 'POST', t);
export const fetchHistory = (token: string, id: string) =>
	request<HistoryEntry[]>(token, studioPath(id, 'history'));
export const recordHistory = (token: string, id: string, summary: string) =>
	request<HistoryEntry | undefined>(token, studioPath(id, 'history'), 'POST', { summary });
export const restoreHistory = (token: string, id: string, entry: string) =>
	request<void>(token, studioPath(id, `history/${encodeURIComponent(entry)}/restore`), 'POST');
export const skipCurrent = (token: string, id: string) =>
	request<void>(token, studioPath(id, 'skip'), 'POST');
