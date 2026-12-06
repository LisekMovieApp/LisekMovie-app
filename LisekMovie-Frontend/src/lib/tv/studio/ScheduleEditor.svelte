<!--
  Faza 26/27 — a channel's schedules (ramówki). A channel has several
  schedules, each in force on some weekdays (or only between two dates);
  the default plays on days no other schedule covers. The week view shows
  which schedule is in force on each day, and the day preview what plays
  then. Below: the slots of the selected schedule (what, in which order,
  how much, at what time, which ads around it) and a search over the
  libraries to add one. Saving replans the channel.
-->
<script lang="ts">
	import Icon from '$lib/components/Icon.svelte';
	import FillerPicker from '$lib/tv/FillerPicker.svelte';
	import RulesEditor from '$lib/tv/RulesEditor.svelte';
	import { SLOT_POSITIONS } from '$lib/tv/sets';
	import SourceSearch from '$lib/tv/studio/SourceSearch.svelte';
	import { shiftTime, slotClipboard } from '$lib/tv/studio/studio.svelte';
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { getLocale, t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import {
		ALL_DAYS,
		MAX_SLOTS,
		MID_MODES,
		PLAY_ORDERS,
		SLOT_MODES,
		START_MODES,
		TAIL_MODES,
		WEEKDAYS,
		blankSchedule,
		createSchedule,
		dayOn,
		daysOf,
		daysPreset,
		deleteSchedule,
		duplicateSchedule,
		entryLength,
		errorCode,
		fetchChannels,
		fetchDay,
		fetchPresets,
		fetchFolders,
		fetchAllFiles,
		type FillerFolder,
		type FillerFile,
		fetchProgress,
		fetchScheduleSlots,
		fetchSchedules,
		fetchWeek,
		formatLength,
		moveItem,
		newSlot,
		normalizeMode,
		rebuildChannel,
		resetProgress,
		saveScheduleSlots,
		scheduleInput,
		scheduleProblem,
		searchSources,
		slotProblem,
		toInput,
		todayIn,
		toggleDay,
		updateSchedule,
		weekdayOf,
		type AdminChannel,
		type FillerPreset,
		type PlayoutEntry,
		type Schedule,
		type ScheduleInput,
		type ScheduleIssue,
		type Slot,
		type SlotInput,
		type SlotProgress,
		type SourceHit,
		type WeekPlan
	} from '$lib/tv/api';

	type Row = { key: number; slot: SlotInput; label: string; id: string | null };

	let {
		channelId,
		embedded = false,
		onsaved
	}: {
		channelId: string;
		/** Faza 30: inside the studio (no page chrome, the full width). */
		embedded?: boolean;
		/** After the slots of a schedule were saved (the studio records the history). */
		onsaved?: (summary: string) => void;
	} = $props();
	let token = $state('');
	let channel = $state<AdminChannel | null>(null);
	let channels = $state<AdminChannel[]>([]);
	let presets = $state<FillerPreset[]>([]);
	/** Faza 30: for the filler pickers' "what is missing". */
	let fillerFolders = $state<FillerFolder[]>([]);
	let fillerFiles = $state<FillerFile[]>([]);
	async function loadFillers() {
		[presets, fillerFolders, fillerFiles] = await Promise.all([
			fetchPresets(token).catch(() => presets),
			fetchFolders(token).catch(() => [] as FillerFolder[]),
			fetchAllFiles(token).catch(() => [] as FillerFile[])
		]);
	}
	let schedules = $state<Schedule[]>([]);
	let selectedId = $state('');
	let settings = $state<ScheduleInput | null>(null);
	let savedSettings = $state('');
	let week = $state<WeekPlan | null>(null);
	let rows = $state<Row[]>([]);
	let saved = $state('[]');
	let loading = $state(true);
	let loadFailed = $state(false);
	let slotsLoading = $state(false);
	let errorKey = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let busy = $state(false);
	let query = $state('');
	let hits = $state<SourceHit[]>([]);
	let searching = $state(false);
	let copyTo = $state('');
	let copyName = $state('');
	let dayDate = $state('');
	let day = $state<PlayoutEntry[]>([]);
	let dayLoading = $state(false);
	let dayFailed = $state(false);
	let warnings = $state<string[]>([]);
	let progress = $state<SlotProgress[]>([]);
	let confirming = $state<'reset' | 'delete' | null>(null);
	let counter = 0;
	let searchTimer: ReturnType<typeof setTimeout> | undefined;

	const snapshot = (list: Row[]) => JSON.stringify(list.map((r) => r.slot));
	const dirty = $derived(snapshot(rows) !== saved);
	const settingsDirty = $derived(settings !== null && JSON.stringify(settings) !== savedSettings);
	const problem = $derived(rows.map((r) => slotProblem(r.slot)).find((p) => p !== null) ?? null);
	const selected = $derived(schedules.find((s) => s.id === selectedId) ?? null);
	const settingsProblem = $derived(settings && selected ? scheduleProblem(settings, selected.is_default) : null);
	const scheduleById = (id: string | null | undefined) => schedules.find((s) => s.id === id) ?? null;

	function rowsFrom(slots: Slot[]) {
		return slots.map((s) => ({ key: ++counter, slot: toInput(s), label: s.source_label ?? '', id: s.id }));
	}

	async function load() {
		loading = true;
		loadFailed = false;
		try {
			const [list, filler, own] = await Promise.all([fetchChannels(token), fetchPresets(token), fetchSchedules(token, channelId)]);
			channel = list.find((c) => c.id === channelId) ?? null;
			channels = list;
			presets = filler;
			schedules = own;
			void loadFillers();
			if (!channel) {
				loadFailed = true;
				return;
			}
			copyTo = channelId;
			dayDate = todayIn(channel.timezone);
			const keep = own.find((s) => s.id === selectedId) ?? own[0];
			await select(keep?.id ?? '', true);
			await Promise.all([refreshWeek(), refreshDay()]);
		} catch {
			loadFailed = true;
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void load();
		return () => clearTimeout(searchTimer);
	});

	/** Opens a schedule; refuses while the open one has unsaved slots. */
	async function select(id: string, force = false) {
		if (!force && (dirty || settingsDirty)) {
			errorKey = 'tv_admin.errors.save_first';
			return;
		}
		errorKey = null;
		confirming = null;
		selectedId = id;
		const schedule = scheduleById(id);
		settings = schedule ? scheduleInput(schedule) : null;
		savedSettings = JSON.stringify(settings);
		copyName = schedule ? t('tv_admin.copy_name', { name: schedule.name }) : '';
		rows = [];
		saved = '[]';
		if (!schedule) return;
		slotsLoading = true;
		try {
			rows = rowsFrom(await fetchScheduleSlots(token, id));
			saved = snapshot(rows);
			void refreshProgress();
		} catch {
			errorKey = 'admin.load_failed';
		} finally {
			slotsLoading = false;
		}
	}

	async function refreshProgress() {
		if (!selectedId) return;
		try {
			progress = await fetchProgress(token, selectedId);
		} catch {
			progress = [];
		}
	}

	async function startOver(slotId: string) {
		busy = true;
		errorKey = null;
		try {
			await resetProgress(token, slotId);
			await rebuild('refresh', false);
			await refreshProgress();
			notice = 'tv_admin.progress_reset';
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	const progressOf = (id: string | null) => progress.find((p) => p.slot_id === id) ?? null;

	async function refreshSchedules() {
		schedules = await fetchSchedules(token, channelId);
	}

	async function refreshWeek() {
		try {
			week = await fetchWeek(token, channelId, 14);
		} catch {
			week = null;
		}
	}

	async function refreshDay() {
		if (!dayDate) return;
		dayLoading = true;
		dayFailed = false;
		try {
			day = await fetchDay(token, channelId, dayDate);
		} catch {
			day = [];
			dayFailed = true;
		} finally {
			dayLoading = false;
		}
	}

	function showDay(date: string) {
		dayDate = date;
		void refreshDay();
	}

	/** Weekdays no other weekly schedule covers (all, when every day is taken). */
	function freeDays(): number {
		const covered = schedules
			.filter((s) => !s.is_default && s.enabled && !s.date_from)
			.reduce((mask, s) => mask | s.days_of_week, 0);
		const free = ALL_DAYS & ~covered;
		return free === 0 ? ALL_DAYS : free;
	}

	async function addSchedule() {
		if (dirty || settingsDirty) {
			errorKey = 'tv_admin.errors.save_first';
			return;
		}
		busy = true;
		errorKey = null;
		try {
			const input = blankSchedule(schedules, t('tv_admin.new_schedule_name', { n: schedules.length }));
			input.days_of_week = freeDays();
			const created = await createSchedule(token, channelId, input);
			await refreshSchedules();
			await select(created.id, true);
			await replanned();
			notice = 'tv_admin.schedule_created';
		} catch (error) {
			errorKey = errorCode(error) === 'too_many_schedules' ? 'tv_admin.errors.too_many_schedules' : 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	async function saveSettings() {
		if (!settings || !selected || settingsProblem || busy) return;
		busy = true;
		errorKey = null;
		notice = null;
		try {
			const body = { ...settings, name: settings.name.trim() };
			const updated = await updateSchedule(token, selected.id, body);
			await refreshSchedules();
			settings = scheduleInput(updated);
			savedSettings = JSON.stringify(settings);
			await replanned();
			notice = 'tv_admin.saved_replanning';
		} catch (error) {
			errorKey = scheduleError(errorCode(error));
		} finally {
			busy = false;
		}
	}

	function scheduleError(code: string | null): string {
		switch (code) {
			case 'invalid_schedule_name':
				return 'tv_admin.problem_schedule_name';
			case 'invalid_color':
				return 'tv_admin.problem_color';
			case 'invalid_days':
				return 'tv_admin.problem_days';
			case 'invalid_priority':
				return 'tv_admin.problem_priority';
			case 'invalid_dates':
				return 'tv_admin.problem_dates';
			case 'too_many_schedules':
				return 'tv_admin.errors.too_many_schedules';
			default:
				return 'tv_admin.errors.save_failed';
		}
	}

	async function removeSchedule() {
		if (!selected || selected.is_default) return;
		if (confirming !== 'delete') {
			confirming = 'delete';
			return;
		}
		confirming = null;
		busy = true;
		errorKey = null;
		try {
			await deleteSchedule(token, selected.id);
			await refreshSchedules();
			await select(schedules[0]?.id ?? '', true);
			await replanned();
			notice = 'tv_admin.schedule_deleted';
		} catch {
			errorKey = 'tv_admin.errors.delete_failed';
		} finally {
			busy = false;
		}
	}

	async function copySchedule() {
		if (!selected || !copyTo || !copyName.trim()) return;
		busy = true;
		errorKey = null;
		try {
			const copy = await duplicateSchedule(token, selected.id, copyTo, copyName.trim());
			if (copyTo === channelId) {
				await refreshSchedules();
				await select(copy.id, true);
				await replanned();
			}
			notice = 'tv_admin.schedule_copied';
		} catch (error) {
			errorKey = errorCode(error) === 'too_many_schedules' ? 'tv_admin.errors.too_many_schedules' : 'tv_admin.errors.copy_failed';
		} finally {
			busy = false;
		}
	}

	function onSearch() {
		clearTimeout(searchTimer);
		if (query.trim().length < 2) {
			hits = [];
			return;
		}
		searchTimer = setTimeout(async () => {
			searching = true;
			try {
				hits = await searchSources(token, query.trim());
			} catch {
				hits = [];
			} finally {
				searching = false;
			}
		}, 250);
	}

	function add(hit: SourceHit) {
		if (rows.length >= MAX_SLOTS) {
			errorKey = 'tv_admin.errors.too_many_slots';
			return;
		}
		rows = [...rows, { key: ++counter, slot: newSlot(hit), label: hit.title, id: null }];
		query = '';
		hits = [];
	}

	// Faza 30: several entries at once — copy, paste (also into another
	// schedule or channel: the clipboard lives in this browser tab), delete,
	// move the start time, change the source.
	let marked = $state<number[]>([]);
	let shiftBy = $state(30);
	let bulkSource = $state<SourceHit | null>(null);
	const markedRows = $derived(rows.filter((r) => marked.includes(r.key)));

	function toggleMark(key: number, on: boolean) {
		marked = on ? [...marked, key] : marked.filter((k) => k !== key);
	}

	function copyMarked() {
		slotClipboard.set(markedRows.map((r) => ({ slot: { ...r.slot }, label: r.label })));
		notice = 'tv_admin.bulk_copied';
	}

	function pasteSlots() {
		const items = slotClipboard.get();
		if (items.length === 0) return;
		if (rows.length + items.length > MAX_SLOTS) {
			errorKey = 'tv_admin.errors.too_many_slots';
			return;
		}
		rows = [...rows, ...items.map((item) => ({ key: ++counter, slot: { ...item.slot }, label: item.label, id: null }))];
	}

	function deleteMarked() {
		rows = rows.filter((r) => !marked.includes(r.key));
		marked = [];
	}

	function shiftMarked(minutes: number) {
		rows = rows.map((r) => (marked.includes(r.key) && r.slot.start_time ? { ...r, slot: { ...r.slot, start_time: shiftTime(r.slot.start_time, minutes) } } : r));
	}

	function setMarkedSource(hit: SourceHit) {
		rows = rows.map((r) => (marked.includes(r.key) ? { ...r, slot: { ...r.slot, source_kind: hit.kind, source_id: hit.id }, label: hit.title } : r));
		bulkSource = null;
	}

	function onEditorKey(event: KeyboardEvent) {
		if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLSelectElement) return;
		const mod = event.ctrlKey || event.metaKey;
		if (mod && event.key.toLowerCase() === 'c' && marked.length > 0) {
			event.preventDefault();
			copyMarked();
		} else if (mod && event.key.toLowerCase() === 'v') {
			event.preventDefault();
			pasteSlots();
		} else if (mod && event.key.toLowerCase() === 'd' && marked.length > 0) {
			event.preventDefault();
			copyMarked();
			pasteSlots();
		} else if ((event.key === 'Delete' || event.key === 'Backspace') && marked.length > 0) {
			event.preventDefault();
			deleteMarked();
		} else if (mod && event.key.toLowerCase() === 's') {
			event.preventDefault();
			void save();
		}
	}

	function patch(index: number, change: Partial<SlotInput>) {
		rows = rows.map((r, i) => (i === index ? { ...r, slot: normalizeMode({ ...r.slot, ...change }) } : r));
	}

	function setDays(index: number, mask: number) {
		patch(index, { days_of_week: mask });
	}

	function setScheduleDays(mask: number) {
		if (settings) settings = { ...settings, days_of_week: mask };
	}

	function setDated(on: boolean) {
		if (!settings || !channel) return;
		const today = todayIn(channel.timezone);
		settings = on ? { ...settings, date_from: today, date_to: today } : { ...settings, date_from: null, date_to: null };
	}

	async function save() {
		if (problem || busy || !selected) return;
		busy = true;
		errorKey = null;
		notice = null;
		try {
			const result = await saveScheduleSlots(
				token,
				selected.id,
				rows.map((r) => r.slot)
			);
			rows = rowsFrom(result);
			saved = snapshot(rows);
			await refreshSchedules();
			notice = 'tv_admin.saved_replanning';
			onsaved?.(t('tv_admin.history_slots', { name: selected.name, count: rows.length }));
			await rebuild('refresh', false);
			await refreshWeek();
		} catch (error) {
			const code = errorCode(error);
			errorKey = code === 'invalid_slot' ? 'tv_admin.errors.invalid_slot' : 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	/** After a change to the schedules: replan, then refresh the views. */
	async function replanned() {
		await rebuild('refresh', false);
		await refreshWeek();
	}

	async function rebuild(mode: 'continue' | 'refresh' | 'reset', manual = true) {
		if (manual) busy = true;
		confirming = null;
		try {
			const result = await rebuildChannel(token, channelId, mode);
			warnings = result.warnings;
			await refreshDay();
			void refreshProgress();
			if (manual) notice = 'tv_admin.rebuilt';
		} catch {
			errorKey = 'tv_admin.errors.rebuild_failed';
		} finally {
			if (manual) busy = false;
		}
	}

	function discard() {
		void select(selectedId, true);
	}

	function clock(iso: string) {
		return new Intl.DateTimeFormat(getLocale(), {
			hour: '2-digit',
			minute: '2-digit',
			timeZone: channel?.timezone
		}).format(new Date(iso));
	}

	function shortDate(date: string) {
		return new Intl.DateTimeFormat(getLocale(), { day: '2-digit', month: '2-digit', timeZone: 'UTC' }).format(
			new Date(`${date}T12:00:00Z`)
		);
	}

	function longDate(date: string) {
		return new Intl.DateTimeFormat(getLocale(), { weekday: 'long', day: 'numeric', month: 'long', timeZone: 'UTC' }).format(
			new Date(`${date}T12:00:00Z`)
		);
	}

	function daysLabel(mask: number) {
		const preset = daysPreset(mask);
		if (preset === 'all') return t('tv_admin.days_all');
		if (preset === 'weekdays') return t('tv_admin.days_weekdays');
		if (preset === 'weekend') return t('tv_admin.days_weekend');
		return daysOf(mask)
			.map((d) => t(`tv_admin.day.${WEEKDAYS[d]}`))
			.join(' ');
	}

	function scheduleSummary(s: Schedule) {
		if (s.is_default) return t('tv_admin.schedule_fallback');
		const days = daysLabel(s.days_of_week);
		return s.date_from && s.date_to
			? t('tv_admin.schedule_dated', { days, from: shortDate(s.date_from), to: shortDate(s.date_to) })
			: days;
	}

	function issueText(issue: ScheduleIssue) {
		if (issue.kind === 'uncovered_days') return t('tv_admin.issue_uncovered', { days: daysLabel(issue.days_of_week) });
		if (issue.kind === 'overlap')
			return t('tv_admin.issue_overlap', {
				first: scheduleById(issue.first)?.name ?? '?',
				second: scheduleById(issue.second)?.name ?? '?',
				days: daysLabel(issue.days_of_week)
			});
		return t('tv_admin.issue_empty', { name: scheduleById(issue.schedule)?.name ?? '?' });
	}

	const field =
		'rounded-md border border-neutral-700 bg-black px-2 py-1.5 text-sm text-neutral-100 focus:border-gold';
	const button =
		'rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 transition-colors hover:border-gold-dim disabled:opacity-50';
	const kindBadge: Record<string, string> = {
		content: 'bg-gold/20 text-gold',
		pre: 'bg-sky-500/20 text-sky-300',
		mid: 'bg-sky-500/20 text-sky-300',
		post: 'bg-sky-500/20 text-sky-300',
		tail: 'bg-sky-500/20 text-sky-300',
		pad: 'bg-white/10 text-neutral-300',
		next: 'bg-violet-500/20 text-violet-300',
		ident: 'bg-emerald-500/20 text-emerald-300'
	};
	/** Keyboard shortcuts shown as tooltips (not translated). */
	const SHORTCUTS: Record<string, string> = { 'Ctrl+C': 'Ctrl+C', 'Ctrl+V': 'Ctrl+V', 'Delete': 'Delete' };
</script>

<svelte:window onkeydown={onEditorKey} />
<svelte:head>{#if !embedded}<title>{channel?.name ?? t('tv_admin.schedule')} · LisekMovie</title>{/if}</svelte:head>

<div class={embedded ? '' : 'min-h-screen bg-base px-4 py-8 md:px-8'}>
	<div class={embedded ? '' : 'mx-auto max-w-5xl'}>
		{#if !embedded}
			<a href={resolve('/admin/tv')} class="inline-flex items-center gap-1 text-sm text-neutral-400 hover:text-gold">
				<Icon name="back" class="size-4" />{t('tv_admin.back_to_channels')}
			</a>
		{/if}
		{#if loading}
			<p class="mt-4 text-sm text-neutral-400">{t('admin.loading')}</p>
		{:else if loadFailed || !channel}
			<p class="mt-4 text-sm text-red-400">{t('admin.load_failed')}</p>
			<button type="button" class="{button} mt-2" onclick={load}>{t('tv_admin.retry')}</button>
		{:else}
			<h1 class="mt-2 text-2xl font-semibold text-neutral-100">
				{t('tv_admin.schedule_of', { number: channel.number, name: channel.name })}
			</h1>
			<p class="mt-1 text-sm text-neutral-400">{t('tv_admin.schedules_hint', { zone: channel.timezone })}</p>
			{#if channel.timeshift_of}
				<p class="mt-3 rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-sm text-amber-200">
					{t('tv_admin.timeshift_notice', {
						name: channels.find((c) => c.id === channel?.timeshift_of)?.name ?? '?',
						minutes: channel.timeshift_minutes
					})}
				</p>
			{/if}

			{#if errorKey}<p role="alert" class="mt-3 text-sm text-red-400">{t(errorKey)}</p>{/if}
			{#if notice}<p role="status" class="mt-3 text-sm text-green-400">{t(notice)}</p>{/if}

			<!-- Schedules ----------------------------------------------------------->
			<section class="mt-6" aria-label={t('tv_admin.schedules')}>
				<div class="flex flex-wrap items-center gap-2" role="tablist" aria-label={t('tv_admin.schedules')}>
					{#each schedules as s (s.id)}
						<button
							type="button"
							role="tab"
							aria-selected={s.id === selectedId}
							class="flex items-center gap-2 rounded-full border px-3 py-1.5 text-sm transition-colors {s.id === selectedId
								? 'border-gold bg-white/10 text-neutral-100'
								: 'border-white/10 bg-white/5 text-neutral-300 hover:border-gold-dim'} {s.enabled ? '' : 'opacity-50'}"
							onclick={() => select(s.id)}
						>
							<span class="h-3 w-3 shrink-0 rounded-full" style:background-color={s.color} aria-hidden="true"></span>
							<span class="font-medium">{s.name}</span>
							<span class="text-xs text-neutral-500">{scheduleSummary(s)}</span>
							{#if !s.enabled}<span class="text-xs text-neutral-500">{t('tv_admin.schedule_off')}</span>{/if}
						</button>
					{/each}
					<button type="button" class={button} disabled={busy} onclick={addSchedule}>+ {t('tv_admin.add_schedule')}</button>
				</div>
				{#each week?.issues ?? [] as issue (JSON.stringify(issue))}
					<p class="mt-2 text-xs text-amber-400">{issueText(issue)}</p>
				{/each}
			</section>

			<!-- Week view ------------------------------------------------------------>
			<section class="mt-6" aria-label={t('tv_admin.week_title')}>
				<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.week_title')}</h2>
				<p class="text-xs text-neutral-500">{t('tv_admin.week_hint')}</p>
				{#if !week}
					<p class="mt-2 text-sm text-neutral-400">{t('tv_admin.week_unavailable')}</p>
				{:else}
					<div class="mt-2 grid grid-cols-2 gap-2 sm:grid-cols-4 md:grid-cols-7">
						{#each week.days as d (d.date)}
							{@const s = scheduleById(d.schedule_id)}
							<button
								type="button"
								aria-pressed={d.date === dayDate}
								class="flex flex-col items-start gap-1 rounded-lg border p-2 text-left text-xs transition-colors {d.date === dayDate
									? 'border-gold bg-white/10'
									: 'border-white/10 bg-surface/60 hover:border-gold-dim'}"
								onclick={() => showDay(d.date)}
							>
								<span class="text-neutral-400">
									{t(`tv_admin.day.${WEEKDAYS[weekdayOf(d.date)]}`)} {shortDate(d.date)}
								</span>
								<span class="flex w-full items-center gap-1.5 truncate font-medium text-neutral-100">
									<span class="h-2.5 w-2.5 shrink-0 rounded-full" style:background-color={s?.color ?? '#525252'} aria-hidden="true"></span>
									<span class="truncate">{s?.name ?? t('tv_admin.no_schedule')}</span>
								</span>
							</button>
						{/each}
					</div>
				{/if}
			</section>

			<!-- Settings of the selected schedule ------------------------------------>
			{#if selected && settings}
				<section class="mt-6 rounded-lg border border-white/10 bg-surface/60 p-4" aria-label={t('tv_admin.schedule_settings')}>
					<h2 class="flex items-center gap-2 text-lg font-semibold text-neutral-100">
						<span class="h-3 w-3 rounded-full" style:background-color={settings.color} aria-hidden="true"></span>
						{t('tv_admin.schedule_settings')}
					</h2>
					{#if selected.is_default}<p class="text-xs text-neutral-500">{t('tv_admin.default_hint')}</p>{/if}
					<div class="mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
						<label class="flex flex-col gap-1 text-xs text-neutral-400 sm:col-span-2">
							{t('tv_admin.schedule_name')}
							<input class={field} maxlength="60" bind:value={settings.name} />
						</label>
						<label class="flex flex-col gap-1 text-xs text-neutral-400">
							{t('tv_admin.schedule_color')}
							<input type="color" class="h-9 w-full cursor-pointer rounded-md border border-neutral-700 bg-black" bind:value={settings.color} />
						</label>
						{#if !selected.is_default}
							<label class="flex flex-col gap-1 text-xs text-neutral-400">
								{t('tv_admin.schedule_priority')}
								<input type="number" min="-100" max="100" step="1" class={field} bind:value={settings.priority} />
							</label>
						{/if}
					</div>
					{#if !selected.is_default}
						<div class="mt-3 flex flex-wrap items-center gap-1.5" role="group" aria-label={t('tv_admin.slot_days')}>
							{#each WEEKDAYS as wd, d (wd)}
								<button
									type="button"
									aria-pressed={dayOn(settings.days_of_week, d)}
									class="rounded px-2.5 py-1 text-xs {dayOn(settings.days_of_week, d) ? 'text-black' : 'bg-white/5 text-neutral-400'}"
									style:background-color={dayOn(settings.days_of_week, d) ? settings.color : undefined}
									onclick={() => settings && setScheduleDays(toggleDay(settings.days_of_week, d))}
								>
									{t(`tv_admin.day.${wd}`)}
								</button>
							{/each}
							<button type="button" class="ml-2 text-xs text-neutral-400 hover:text-gold" onclick={() => setScheduleDays(ALL_DAYS)}>{t('tv_admin.days_all')}</button>
							<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={() => setScheduleDays(0b0011111)}>{t('tv_admin.days_weekdays')}</button>
							<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={() => setScheduleDays(0b1100000)}>{t('tv_admin.days_weekend')}</button>
						</div>
						<div class="mt-3 flex flex-wrap items-end gap-3">
							<label class="flex items-center gap-2 text-sm text-neutral-300">
								<input type="checkbox" checked={!!settings.date_from} onchange={(e) => setDated(e.currentTarget.checked)} />
								{t('tv_admin.schedule_dated_toggle')}
							</label>
							{#if settings.date_from}
								<label class="flex flex-col gap-1 text-xs text-neutral-400">
									{t('tv_admin.date_from')}
									<input type="date" class={field} bind:value={settings.date_from} />
								</label>
								<label class="flex flex-col gap-1 text-xs text-neutral-400">
									{t('tv_admin.date_to')}
									<input type="date" class={field} bind:value={settings.date_to} />
								</label>
							{/if}
							<label class="flex items-center gap-2 text-sm text-neutral-300">
								<input type="checkbox" bind:checked={settings.enabled} />
								{t('tv_admin.schedule_enabled')}
							</label>
						</div>
						<p class="mt-2 text-xs text-neutral-500">{t('tv_admin.schedule_rules')}</p>
					{/if}
					{#if settingsProblem}<p class="mt-2 text-xs text-red-400">{t(settingsProblem)}</p>{/if}
					<div class="mt-3 flex flex-wrap items-center gap-2">
						<button
							type="button"
							class="rounded-md bg-gold px-4 py-1.5 text-sm font-medium text-black hover:bg-gold-dim disabled:opacity-50"
							disabled={!settingsDirty || !!settingsProblem || busy}
							onclick={saveSettings}
						>
							{t('tv_admin.save_settings')}
						</button>
						{#if !selected.is_default}
							<button type="button" class={button} disabled={busy} onclick={removeSchedule}>
								{confirming === 'delete' ? t('tv_admin.confirm_delete') : t('tv_admin.delete_schedule')}
							</button>
						{/if}
						<span class="grow"></span>
						<label class="flex flex-col gap-1 text-xs text-neutral-400">
							{t('tv_admin.copy_to')}
							<select class={field} bind:value={copyTo}>
								{#each channels as other (other.id)}
									<option value={other.id}>{other.number} {other.name}{other.id === channelId ? ` (${t('tv_admin.this_channel')})` : ''}</option>
								{/each}
							</select>
						</label>
						<label class="flex flex-col gap-1 text-xs text-neutral-400">
							{t('tv_admin.copy_as')}
							<input class={field} maxlength="60" bind:value={copyName} />
						</label>
						<button type="button" class={button} disabled={busy || !copyName.trim() || dirty} onclick={copySchedule}>
							{t('tv_admin.copy_schedule')}
						</button>
					</div>
				</section>

				<!-- Slots of the selected schedule -------------------------------------->
				<section class="mt-6 rounded-lg border border-white/10 bg-surface/60 p-4">
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.add_source')}
						<input
							class="{field} px-3 py-2"
							type="search"
							bind:value={query}
							oninput={onSearch}
							placeholder={t('tv_admin.search_placeholder')}
						/>
					</label>
					{#if searching}
						<p class="mt-2 text-xs text-neutral-500">{t('tv_admin.searching')}</p>
					{:else if hits.length > 0}
						<ul class="mt-2 max-h-64 overflow-y-auto rounded-md ring-1 ring-white/10">
							{#each hits as hit (hit.kind + hit.id)}
								<li>
									<button
										type="button"
										class="flex w-full items-center gap-3 px-3 py-2 text-left text-sm hover:bg-white/5"
										onclick={() => add(hit)}
									>
										<span class="rounded bg-white/10 px-2 py-0.5 text-xs text-neutral-300">
											{t(`tv_admin.kind.${hit.kind}`)}
										</span>
										<span class="min-w-0 flex-1 truncate text-neutral-100">{hit.title}</span>
										{#if hit.detail}<span class="text-xs text-neutral-500">{hit.detail}</span>{/if}
									</button>
								</li>
							{/each}
						</ul>
					{:else if query.trim().length >= 2}
						<p class="mt-2 text-xs text-neutral-500">{t('tv_admin.no_hits')}</p>
					{/if}
				</section>

				<section class="mt-6" aria-label={t('tv_admin.slots')}>
					<h2 class="mb-2 text-lg font-semibold text-neutral-100">{t('tv_admin.slots_of', { name: selected.name })}</h2>
					{#if slotsLoading}
						<p class="text-sm text-neutral-400">{t('admin.loading')}</p>
					{:else if rows.length === 0}
						<p class="text-sm text-neutral-400">{t('tv_admin.no_slots')}</p>
					{/if}
					<div class="sticky top-0 z-10 mb-3 flex flex-wrap items-center gap-2 rounded-md border border-white/10 bg-base/95 px-3 py-2 text-xs text-neutral-300" role="toolbar" aria-label={t('tv_admin.bulk_toolbar')}>
						<label class="flex items-center gap-1"><input type="checkbox" checked={rows.length > 0 && marked.length === rows.length} onchange={(e) => (marked = e.currentTarget.checked ? rows.map((r) => r.key) : [])} />{t('tv_admin.select_all')}</label>
						<span class="text-neutral-500">{t('tv_admin.selected', { count: marked.length })}</span>
						<button type="button" class={button} disabled={marked.length === 0} onclick={copyMarked} title={SHORTCUTS['Ctrl+C']}>{t('tv_admin.bulk_copy')}</button>
						<button type="button" class={button} disabled={slotClipboard.size() === 0} onclick={pasteSlots} title={SHORTCUTS['Ctrl+V']}>{t('tv_admin.bulk_paste', { count: slotClipboard.size() })}</button>
						<button type="button" class={button} disabled={marked.length === 0} onclick={deleteMarked} title={SHORTCUTS['Delete']}>{t('tv_admin.bulk_delete')}</button>
						<span class="flex items-center gap-1">
							<input type="number" class="{field} w-20 py-1" min="-720" max="720" step="5" bind:value={shiftBy} aria-label={t('tv_admin.bulk_shift_minutes')} />
							<button type="button" class={button} disabled={marked.length === 0} onclick={() => shiftMarked(Math.round(shiftBy))}>{t('tv_admin.bulk_shift')}</button>
						</span>
						<button type="button" class={button} disabled={marked.length === 0} onclick={() => (bulkSource = bulkSource ? null : ({} as SourceHit))}>{t('tv_admin.bulk_source')}</button>
						<span class="text-neutral-500">{t('tv_admin.bulk_keys')}</span>
					</div>
					{#if bulkSource && marked.length > 0}
						<div class="mb-3 rounded-md border border-white/10 p-3">
							<SourceSearch {token} onpick={setMarkedSource} />
						</div>
					{/if}
					<ol class="flex flex-col gap-3">
						{#each rows as row, index (row.key)}
							{@const slot = row.slot}
							<li class="rounded-lg border border-l-[3px] border-white/10 bg-surface/60 p-4" style:border-left-color={selected.color}>
								<div class="flex flex-wrap items-center gap-2">
									<input type="checkbox" aria-label={t('tv_admin.bulk_mark', { n: index + 1 })} checked={marked.includes(row.key)} onchange={(e) => toggleMark(row.key, e.currentTarget.checked)} />
									<span class="text-sm font-semibold text-gold">{index + 1}.</span>
									<span class="rounded bg-white/10 px-2 py-0.5 text-xs text-neutral-300">
										{t(`tv_admin.kind.${slot.source_kind}`)}
									</span>
									<span class="min-w-0 flex-1 truncate font-medium text-neutral-100">{row.label}</span>
									<button type="button" class={button} disabled={index === 0} aria-label={t('tv_admin.move_up')}
										onclick={() => (rows = moveItem(rows, index, index - 1))}><Icon name="chevron_up" class="size-4" /></button>
									<button type="button" class={button} disabled={index === rows.length - 1} aria-label={t('tv_admin.move_down')}
										onclick={() => (rows = moveItem(rows, index, index + 1))}><Icon name="chevron_down" class="size-4" /></button>
									<button type="button" class={button} onclick={() => (rows = rows.filter((_, i) => i !== index))}>
										{t('tv_admin.remove_slot')}
									</button>
								</div>

								<div class="mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
									<label class="flex flex-col gap-1 text-xs text-neutral-400">
										{t('tv_admin.slot_time')}
										<input
											type="time"
											class={field}
											value={slot.start_time ?? ''}
											onchange={(e) => patch(index, { start_time: e.currentTarget.value || null })}
										/>
									</label>
									{#if slot.start_time}
										<label class="flex flex-col gap-1 text-xs text-neutral-400">
											{t('tv_admin.slot_start_mode')}
											<select class={field} value={slot.start_mode} onchange={(e) => patch(index, { start_mode: e.currentTarget.value })}>
												{#each START_MODES as m (m)}<option value={m}>{t(`tv_admin.start_mode.${m}`)}</option>{/each}
											</select>
										</label>
									{/if}
									<label class="flex flex-col gap-1 text-xs text-neutral-400">
										{t('tv_admin.slot_order')}
										<select class={field} value={slot.play_order} onchange={(e) => patch(index, { play_order: e.currentTarget.value })}>
											{#each PLAY_ORDERS as o (o)}<option value={o}>{t(`tv_admin.order.${o}`)}</option>{/each}
										</select>
									</label>
									<label class="flex flex-col gap-1 text-xs text-neutral-400">
										{t('tv_admin.slot_mode')}
										<select class={field} value={slot.mode} onchange={(e) => patch(index, { mode: e.currentTarget.value })}>
											{#each SLOT_MODES as m (m)}<option value={m}>{t(`tv_admin.mode.${m}`)}</option>{/each}
										</select>
									</label>
									{#if slot.mode === 'multiple'}
										<label class="flex flex-col gap-1 text-xs text-neutral-400">
											{t('tv_admin.slot_count_label')}
											<input type="number" min="1" max="100" class={field} value={slot.count ?? ''}
												onchange={(e) => patch(index, { count: Number(e.currentTarget.value) || null })} />
										</label>
									{:else if slot.mode === 'duration'}
										<label class="flex flex-col gap-1 text-xs text-neutral-400">
											{t('tv_admin.slot_duration')}
											<input type="number" min="1" max="1440" class={field} value={slot.duration_minutes ?? ''}
												onchange={(e) => patch(index, { duration_minutes: Number(e.currentTarget.value) || null })} />
										</label>
										<label class="flex flex-col gap-1 text-xs text-neutral-400">
											{t('tv_admin.slot_tail')}
											<select class={field} value={slot.tail_mode} onchange={(e) => patch(index, { tail_mode: e.currentTarget.value })}>
												{#each TAIL_MODES as m (m)}<option value={m}>{t(`tv_admin.tail.${m}`)}</option>{/each}
											</select>
										</label>
									{/if}
								</div>

								<div class="mt-3 flex flex-wrap items-center gap-1.5" role="group" aria-label={t('tv_admin.slot_days')}>
									{#each WEEKDAYS as wd, d (wd)}
										<button
											type="button"
											aria-pressed={dayOn(slot.days_of_week, d)}
											class="rounded px-2.5 py-1 text-xs {dayOn(slot.days_of_week, d) ? 'bg-gold text-black' : 'bg-white/5 text-neutral-400'}"
											onclick={() => setDays(index, toggleDay(slot.days_of_week, d))}
										>
											{t(`tv_admin.day.${wd}`)}
										</button>
									{/each}
									<button type="button" class="ml-2 text-xs text-neutral-400 hover:text-gold" onclick={() => setDays(index, ALL_DAYS)}>
										{t('tv_admin.days_all')}
									</button>
									<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={() => setDays(index, 0b0011111)}>
										{t('tv_admin.days_weekdays')}
									</button>
									<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={() => setDays(index, 0b1100000)}>
										{t('tv_admin.days_weekend')}
									</button>
								</div>

								<div class="mt-3 grid gap-3 sm:grid-cols-3">
									{#each [['pre_filler_id', 'pre'], ['post_filler_id', 'post'], ['tail_filler_id', 'tail']] as [fieldName, kind] (fieldName)}
										{@const key = fieldName as 'pre_filler_id' | 'post_filler_id' | 'tail_filler_id'}
										<FillerPicker label={t(`tv_admin.filler_${kind}`)} {kind} value={slot[key]} {presets} folders={fillerFolders} files={fillerFiles} {token}
											onchange={(id) => patch(index, { [key]: id })} oncreated={loadFillers} />
									{/each}
								</div>

								<div class="mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
									<label class="flex flex-col gap-1 text-xs text-neutral-400">
										{t('tv_admin.slot_mid_mode')}
										<select class={field} value={slot.mid_mode ?? 'none'}
											onchange={(e) => patch(index, { mid_mode: e.currentTarget.value, mid_every_minutes: e.currentTarget.value === 'interval' ? (slot.mid_every_minutes ?? 15) : null })}>
											{#each MID_MODES as m (m)}<option value={m}>{t(`tv_admin.mid_mode.${m}`)}</option>{/each}
										</select>
									</label>
									{#if slot.mid_mode === 'interval'}
										<label class="flex flex-col gap-1 text-xs text-neutral-400">
											{t('tv_admin.slot_mid_every')}
											<input type="number" min="5" max="240" class={field} value={slot.mid_every_minutes ?? ''}
												onchange={(e) => patch(index, { mid_every_minutes: Number(e.currentTarget.value) || null })} />
										</label>
									{/if}
									{#if (slot.mid_mode ?? 'none') !== 'none'}
										<FillerPicker label={t('tv_admin.filler_mid')} kind="mid" value={slot.mid_filler_id} {presets} folders={fillerFolders} files={fillerFiles} {token}
											onchange={(id) => patch(index, { mid_filler_id: id })} oncreated={loadFillers} />
									{/if}
									<label class="flex flex-col gap-1 text-xs text-neutral-400">
										{t('tv_admin.slot_post_every')}
										<input type="number" min="1" max="20" class={field} value={slot.post_every ?? 1}
											onchange={(e) => patch(index, { post_every: Math.round(Number(e.currentTarget.value)) || 1 })} />
									</label>
								</div>
								{#if slot.mid_mode === 'chapters'}<p class="mt-1 text-xs text-neutral-500">{t('tv_admin.mid_chapters_hint')}</p>{/if}

								<div class="mt-3">
									<RulesEditor rules={slot.filler_rules ?? []} {presets} positions={SLOT_POSITIONS} onchange={(next) => patch(index, { filler_rules: next })} />
								</div>

								<div class="mt-3 grid gap-3 sm:grid-cols-2">
									<label class="flex flex-col gap-1 text-xs text-neutral-400">
										{t('tv_admin.slot_title_override')}
										<input class={field} maxlength="200" value={slot.title_override ?? ''}
											onchange={(e) => patch(index, { title_override: e.currentTarget.value.trim() || null })} />
									</label>
									<label class="flex items-center gap-2 pt-5 text-sm text-neutral-300">
										<input type="checkbox" checked={slot.in_guide} onchange={(e) => patch(index, { in_guide: e.currentTarget.checked })} />
										{t('tv_admin.slot_in_guide')}
									</label>
								</div>
								{#if slotProblem(slot)}
									<p class="mt-2 text-xs text-red-400">{t(slotProblem(slot) ?? '')}</p>
								{/if}
								{#if progressOf(row.id)}
									{@const place = progressOf(row.id)}
									<div class="mt-3 flex flex-wrap items-center gap-2 border-t border-white/5 pt-2 text-xs text-neutral-400">
										<span>
											{#if place?.last_title}
												{t('tv_admin.progress_last', { title: place.last_title, subtitle: place.last_subtitle ?? '' })}
											{:else}
												{t('tv_admin.progress_none')}
											{/if}
										</span>
										<span class="text-neutral-500">{t('tv_admin.progress_place', { index: place?.index ?? 0, total: place?.total ?? 0, pass: (place?.pass ?? 0) + 1 })}</span>
										<button type="button" class="ml-auto text-neutral-400 hover:text-gold disabled:opacity-50" disabled={busy || dirty} onclick={() => place && startOver(place.slot_id)}>
											{t('tv_admin.progress_reset_button')}
										</button>
									</div>
								{/if}
							</li>
						{/each}
					</ol>
				</section>

				<div class="sticky bottom-0 mt-6 flex flex-wrap items-center gap-2 border-t border-white/10 bg-base/95 py-3 backdrop-blur">
					<button type="button" disabled={!dirty || !!problem || busy}
						class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim disabled:opacity-50"
						onclick={save}>
						{busy ? t('tv_admin.saving') : t('tv_admin.save_schedule')}
					</button>
					<button type="button" class={button} disabled={(!dirty && !settingsDirty) || busy} onclick={discard}>{t('tv_admin.discard')}</button>
					{#if dirty || settingsDirty}<span class="text-xs text-amber-300">{t('tv_admin.unsaved')}</span>{/if}
					<span class="grow"></span>
					<button type="button" class={button} disabled={busy}
						onclick={() => (confirming === 'reset' ? rebuild('reset') : (confirming = 'reset'))}>
						{confirming === 'reset' ? t('tv_admin.confirm_reset') : t('tv_admin.rebuild_reset')}
					</button>
				</div>
			{/if}

			<!-- What plays on the chosen day ------------------------------------------>
			<section class="mt-8" aria-label={t('tv_admin.day_preview')}>
				<h2 class="text-lg font-semibold text-neutral-100">
					{t('tv_admin.day_preview_of', { date: dayDate ? longDate(dayDate) : '' })}
				</h2>
				<p class="text-xs text-neutral-500">{t('tv_admin.day_preview_hint')}</p>
				{#each warnings as warning (warning)}
					<p class="mt-2 text-xs text-amber-400">{warning}</p>
				{/each}
				{#if dayLoading}
					<p class="mt-2 text-sm text-neutral-400">{t('admin.loading')}</p>
				{:else if dayFailed}
					<p class="mt-2 text-sm text-red-400">{t('tv_admin.errors.preview_failed')}</p>
				{:else if day.length === 0}
					<p class="mt-2 text-sm text-neutral-400">{t('tv_admin.preview_empty')}</p>
				{:else}
					<div class="mt-2 overflow-x-auto rounded-lg ring-1 ring-white/10">
						<table class="w-full text-left text-sm">
							<tbody>
								{#each day as entry (entry.starts_at)}
									{@const owner = scheduleById(entry.schedule_id)}
									<tr class="border-t border-white/5 first:border-0">
										<td class="w-1 p-0" style:background-color={owner?.color ?? 'transparent'} title={owner?.name ?? ''}></td>
										<td class="p-2 whitespace-nowrap text-neutral-400">{clock(entry.starts_at)}</td>
										<td class="p-2">
											<span class="rounded px-2 py-0.5 text-xs {kindBadge[entry.kind] ?? ''}">
												{t(`tv_admin.entry.${entry.kind}`)}
											</span>
										</td>
										<td class="min-w-0 p-2 text-neutral-100">
											{entry.title}
											{#if entry.subtitle}<span class="text-neutral-500"> · {entry.subtitle}</span>{/if}
										</td>
										<td class="p-2 text-xs whitespace-nowrap text-neutral-500">{owner?.name ?? ''}</td>
										<td class="p-2 text-right whitespace-nowrap text-neutral-400">{formatLength(entryLength(entry))}</td>
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
				{/if}
			</section>
		{/if}
	</div>
</div>
