import { describe, expect, it, vi } from 'vitest';
import {
	blankPreset,
	fillerState,
	presetFiles,
	type FillerFolder,
	type FillerFile,
	type FillerPreset,
	ALL_DAYS,
	dayOn,
	daysPreset,
	formatLength,
	iptvLinks,
	moveItem,
	newSlot,
	normalizeMode,
	slotProblem,
	toggleDay
} from './api';

describe('TV helpers (Faza 26)', () => {
	it('handles the weekday mask', () => {
		expect(dayOn(ALL_DAYS, 6)).toBe(true);
		expect(toggleDay(ALL_DAYS, 0)).toBe(126);
		expect(dayOn(toggleDay(0, 2), 2)).toBe(true);
		expect(daysPreset(127)).toBe('all');
		expect(daysPreset(0b0011111)).toBe('weekdays');
		expect(daysPreset(0b1100000)).toBe('weekend');
		expect(daysPreset(5)).toBeNull();
	});

	it('validates slots and clears fields of other modes', () => {
		const slot = newSlot({ id: 'x', kind: 'series' });
		expect(slotProblem(slot)).toBeNull();
		expect(slotProblem({ ...slot, start_time: '25:00' })).toBe('tv_admin.problem_time');
		expect(slotProblem({ ...slot, days_of_week: 0 })).toBe('tv_admin.problem_days');
		expect(slotProblem({ ...slot, mode: 'multiple', count: 0 })).toBe('tv_admin.problem_count');
		expect(slotProblem({ ...slot, mode: 'duration', duration_minutes: 2000 })).toBe('tv_admin.problem_duration');
		const multiple = normalizeMode({ ...slot, mode: 'multiple', count: null, duration_minutes: 30 });
		expect(multiple.count).toBe(1);
		expect(multiple.duration_minutes).toBeNull();
		const one = normalizeMode({ ...slot, mode: 'one', count: 3, duration_minutes: 30 });
		expect([one.count, one.duration_minutes]).toEqual([null, null]);
	});

	it('moves items, formats lengths and builds IPTV links', () => {
		expect(moveItem([1, 2, 3], 0, 2)).toEqual([2, 3, 1]);
		expect(moveItem([1, 2, 3], 1, 9)).toEqual([1, 2, 3]);
		expect(formatLength(3_930_000)).toBe('1:05:30');
		expect(formatLength(330_000)).toBe('5:30');
		expect(iptvLinks('http://h', 'k')).toEqual({
			playlist: 'http://h/iptv/channels.m3u?key=k',
			guide: 'http://h/iptv/epg.xml?key=k'
		});
		expect(iptvLinks('http://h', null).playlist).toBe('http://h/iptv/channels.m3u');
	});
});

describe('schedules (Faza 27)', () => {
	it('validates the settings of a schedule', async () => {
		const { blankSchedule, scheduleProblem } = await import('./api');
		const input = blankSchedule([{ color: '#CCA04D' }], 'B');
		expect(input.color).toBe('#3B82F6');
		expect(scheduleProblem(input, false)).toBeNull();
		expect(scheduleProblem({ ...input, name: ' ' }, false)).toBe('tv_admin.problem_schedule_name');
		expect(scheduleProblem({ ...input, color: 'red' }, false)).toBe('tv_admin.problem_color');
		expect(scheduleProblem({ ...input, priority: 101 }, false)).toBe('tv_admin.problem_priority');
		expect(scheduleProblem({ ...input, days_of_week: 0 }, false)).toBe('tv_admin.problem_days');
		expect(scheduleProblem({ ...input, days_of_week: 0 }, true)).toBeNull();
		expect(scheduleProblem({ ...input, date_from: '2026-12-24' }, false)).toBe('tv_admin.problem_dates');
		expect(scheduleProblem({ ...input, date_from: '2026-12-26', date_to: '2026-12-24' }, false)).toBe('tv_admin.problem_dates');
		expect(scheduleProblem({ ...input, date_from: '2026-12-24', date_to: '2026-12-26' }, false)).toBeNull();
	});

	it('reads weekdays and local dates', async () => {
		const { daysOf, todayIn, weekdayOf } = await import('./api');
		expect(weekdayOf('2026-11-16')).toBe(0);
		expect(weekdayOf('2026-11-22')).toBe(6);
		expect(daysOf(0b1010101)).toEqual([0, 2, 4, 6]);
		const late = new Date('2026-11-15T23:30:00Z');
		expect(todayIn('UTC', late)).toBe('2026-11-15');
		expect(todayIn('Europe/Warsaw', late)).toBe('2026-11-16');
	});

	it('calls the schedule endpoints', async () => {
		const api = await import('./api');
		const fetchMock = vi.fn(async () => new Response('[]', { status: 200 }));
		vi.stubGlobal('fetch', fetchMock);
		await api.fetchSchedules('t', 'c1');
		await api.saveScheduleSlots('t', 's1', []);
		await api.duplicateSchedule('t', 's1', 'c2', 'Kopia');
		await api.fetchDay('t', 'c1', '2026-11-16');
		const calls = fetchMock.mock.calls as unknown as [string, RequestInit][];
		expect(calls.map((c) => c[0])).toEqual([
			'/api/admin/tv/channels/c1/schedules',
			'/api/admin/tv/schedules/s1/slots',
			'/api/admin/tv/schedules/s1/copy',
			'/api/admin/tv/channels/c1/day?date=2026-11-16'
		]);
		expect(JSON.parse(String(calls[2][1].body))).toEqual({ channel_id: 'c2', name: 'Kopia' });
		vi.unstubAllGlobals();
	});
});

describe('logo on screen (Faza 27)', () => {
	it('places the logo in each corner of the mock-up', async () => {
		const { blankWatermark, watermarkBox } = await import('./api');
		const w = { ...blankWatermark(), margin_pct: 9, size_pct: 10, opacity: 0.5 };
		expect(watermarkBox({ ...w, corner: 'top_left' })).toEqual({ left: '9%', right: null, top: '16%', bottom: null, width: '10%', opacity: '0.5' });
		expect(watermarkBox({ ...w, corner: 'bottom_right' })).toMatchObject({ left: null, right: '9%', top: null, bottom: '16%' });
		expect(watermarkBox({ ...w, corner: 'top_right' })).toMatchObject({ right: '9%', top: '16%' });
		expect(watermarkBox({ ...w, corner: 'bottom_left' })).toMatchObject({ left: '9%', bottom: '16%' });
	});

	it('checks the ranges the server accepts', async () => {
		const { blankWatermark, watermarkProblem } = await import('./api');
		const w = blankWatermark();
		expect(watermarkProblem(w)).toBeNull();
		for (const bad of [{ corner: 'middle' }, { size_pct: 50 }, { opacity: 0 }, { margin_pct: 25 }, { delay_seconds: 1.5 }, { fade_seconds: 11 }]) {
			expect(watermarkProblem({ ...w, ...bad })).toBe('tv_admin.wm_problem');
		}
	});
});

describe('ad breaks, filters and cards (Faza 27)', () => {
	it('checks slots with breaks and every-N-th ads', async () => {
		const { newSlot, slotProblem, toInput } = await import('./api');
		const s = newSlot({ id: 'x', kind: 'filter' });
		expect([s.mid_mode, s.post_every]).toEqual(['none', 1]);
		expect(slotProblem({ ...s, mid_mode: 'interval', mid_every_minutes: 2 })).toBe('tv_admin.problem_mid_every');
		expect(slotProblem({ ...s, mid_mode: 'interval', mid_every_minutes: 15 })).toBeNull();
		expect(slotProblem({ ...s, post_every: 21 })).toBe('tv_admin.problem_post_every');
		expect(toInput({ ...s, mid_mode: undefined, post_every: undefined } as never).post_every).toBe(1);
	});

	it('edits ad weights and campaigns', async () => {
		const { fileProblem, hasCampaign } = await import('./api');
		const base = { weight: 1, campaign_from: null, campaign_to: null, campaign_days: 127, campaign_time_from: null, campaign_time_to: null };
		expect(hasCampaign(base)).toBe(false);
		expect(hasCampaign({ ...base, campaign_time_from: '18:00' })).toBe(true);
		expect(hasCampaign({ ...base, campaign_days: 31 })).toBe(true);
		expect(fileProblem({ ...base, weight: 0 })).toBe('tv_admin.problem_weight');
		expect(fileProblem({ ...base, campaign_from: '2026-12-24', campaign_to: '2026-12-01' })).toBe('tv_admin.problem_dates');
		expect(fileProblem(base)).toBeNull();
	});

	it('checks filters and the coming-up card', async () => {
		const { blankBumpers, blankFilter, bumpersProblem, filterProblem, nextUpText, normalizePreset, blankPreset, words } = await import('./api');
		expect(words('Komedia, dramat;\nkryminał ,')).toEqual(['Komedia', 'dramat', 'kryminał']);
		const f = { ...blankFilter(), name: 'Komedie' };
		expect(filterProblem(f)).toBeNull();
		expect(filterProblem({ ...f, item_types: [] })).toBe('tv_admin.problem_item_types');
		expect(filterProblem({ ...f, year_from: 2000, year_to: 1990 })).toBe('tv_admin.problem_years');
		expect(filterProblem({ ...f, min_rating: 12 })).toBe('tv_admin.problem_rating');
		const b = blankBumpers();
		expect(bumpersProblem(b)).toBeNull();
		expect(bumpersProblem({ ...b, next_up_seconds: 40 })).toBe('tv_admin.bumpers_problem');
		expect(bumpersProblem({ ...b, next_up_color: 'gold' })).toBe('tv_admin.bumpers_problem');
		expect(nextUpText('Zaraz: {title} {subtitle}', 'Kiler')).toBe('Zaraz: Kiler');
		expect(normalizePreset({ ...blankPreset(), mode: 'block' }).duration_seconds).toBe(180);
	});
});

describe('wizard, export and import (Faza 27)', () => {
	it('builds the slots of each template', async () => {
		const { templateSlots, slotProblem } = await import('./api');
		const series = { id: 's1', kind: 'series' } as const;
		const [a] = templateSlots('series_247', series, { post: 'ads', mid: null });
		expect([a.mode, a.play_order, a.post_filler_id, a.source_id]).toEqual(['flood', 'season_episode', 'ads', 's1']);
		const [b] = templateSlots('movies_ads', { id: 'l1', kind: 'library' }, { post: 'ads', mid: 'break' });
		expect([b.play_order, b.mid_mode, b.mid_every_minutes, b.mid_filler_id]).toEqual(['shuffle', 'interval', 30, 'break']);
		const [c] = templateSlots('movies_ads', { id: 'l1', kind: 'library' }, { post: null, mid: null });
		expect(c.mid_mode).toBe('none');
		const [d] = templateSlots('night', series, { post: null, mid: null });
		expect([d.start_time, d.mode, d.duration_minutes, d.tail_mode]).toEqual(['22:00', 'duration', 480, 'offline']);
		for (const tpl of ['series_247', 'movies_ads', 'marathon', 'night'] as const) {
			expect(templateSlots(tpl, series, { post: null, mid: 'm' }).every((s) => slotProblem(s) === null)).toBe(true);
		}
	});

	it('names and reads export files', async () => {
		const { exportFileName, parseExport } = await import('./api');
		expect(exportFileName('5', 'Łódź Kino!')).toBe('kanal-5-lodz-kino.json');
		expect(exportFileName('7.1', '***')).toBe('kanal-7.1-tv.json');
		expect(parseExport('{"format":"lisek-tv-channel","version":1,"schedules":[]}')?.version).toBe(1);
		expect(parseExport('{"format":"other","schedules":[]}')).toBeNull();
		expect(parseExport('not json')).toBeNull();
	});
});

describe('filler sets for the channel editor (Faza 30)', () => {
	const folder = (id: string, count: number, enabled = true) => ({ id, path: `/f/${id}`, enabled, file_count: count, category: 'ad', total_ms: 0, problem_count: 0 }) as unknown as FillerFolder;
	const file = (id: string, folderId: string, category: string) => ({ id, folder_id: folderId, path: `/f/${id}.mp4`, duration_ms: 1000, effective_category: category }) as unknown as FillerFile;
	const preset = (kind: string, extra: Partial<FillerPreset> = {}) => ({ ...blankPreset(), id: kind, name: kind, kind, ...extra }) as FillerPreset;

	it('says what is missing instead of a bare "brak"', () => {
		expect(fillerState([], [], [], 'post')).toBe('no_folders');
		expect(fillerState([], [folder('a', 0)], [], 'post')).toBe('no_files');
		expect(fillerState([], [folder('a', 2)], [file('1', 'a', 'ad')], 'post')).toBe('no_sets');
		expect(fillerState([preset('post', { categories: ['ident'] })], [folder('a', 2)], [file('1', 'a', 'ad')], 'post')).toBe('empty_sets');
		expect(fillerState([preset('post', { categories: ['ad'] })], [folder('a', 2)], [file('1', 'a', 'ad')], 'post')).toBe('ok');
	});

	it('finds the files of a set by folder, category and single file, like the engine', () => {
		const files = [file('1', 'a', 'ad'), file('2', 'a', 'ident'), file('3', 'b', 'promo'), file('4', 'off', 'ad')];
		const folders = [folder('a', 2), folder('b', 1), folder('off', 1, false)];
		expect(presetFiles(preset('post', { categories: ['ad'] }), folders, files).map((f) => f.id)).toEqual(['1']);
		expect(presetFiles(preset('post', { folder_ids: ['b'] }), folders, files).map((f) => f.id)).toEqual(['3']);
		expect(presetFiles(preset('post', { file_ids: ['2', '4'] }), folders, files).map((f) => f.id)).toEqual(['2']);
	});
});
