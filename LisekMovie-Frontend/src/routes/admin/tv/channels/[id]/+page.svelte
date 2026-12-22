<!--
  Faza 30 — "Studio kanału": one full-screen editor for a channel.
  Left: the sections and what plays now; middle: the open section (the
  schedules use the whole width); right: the inspector with a live
  mock-up, the channel's health and the selected entry. The top bar has
  the simple / advanced switch, undo and redo of the settings, save, the
  live preview and replanning from scratch. Leaving with unsaved changes
  asks first. On a phone the panels stack and the sections are tabs.
-->
<script lang="ts">
	import { accountRequest, type Account } from '$lib/users/api';
	import { onMount } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { getLocale, t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import ScrollTabs from '$lib/components/ScrollTabs.svelte';
	import TabLabel from '$lib/components/TabLabel.svelte';
	import { STUDIO_ICONS } from '$lib/admin/tabs';
	import WatermarkEditor from '$lib/tv/WatermarkEditor.svelte';
	import FillerPicker from '$lib/tv/FillerPicker.svelte';
	import ScheduleEditor from '$lib/tv/studio/ScheduleEditor.svelte';
	import ProgramTimeline from '$lib/tv/studio/ProgramTimeline.svelte';
	import SourceSearch from '$lib/tv/studio/SourceSearch.svelte';
	import RulesEditor from '$lib/tv/RulesEditor.svelte';
	import { isIdentSet, presetColor, presetsFor, simpleIdents, splitIdents, withSimpleIdents } from '$lib/tv/sets';
	import {
		AD_LEVELS,
		CHANNEL_PRESETS,
		History,
		adFields,
		adLevelOf,
		diffDraft,
		presetChanges,
		type AdLevel,
		type ChannelPreset,
		type StudioDraft
	} from '$lib/tv/studio/studio.svelte';
	import { holdBusy } from '$lib/app/staleClient';
	import {
		QUALITIES,
		TEMPLATES,
		blankBumpers,
		blankWatermark,
		bumpersProblem,
		createDefaultPresets,
		deleteChannel,
		deleteLogo,
		errorCode,
		exportChannel,
		exportFileName,
		fetchAllFiles,
		fetchChannels,
		fetchEpg,
		fetchFolders,
		fetchHealth,
		fetchHistory,
		fetchPresets,
		fetchScheduleSlots,
		fetchSchedules,
		logoUrl,
		nextUpText,
		previewChannel,
		previewEpg,
		rebuildChannel,
		recordHistory,
		restoreHistory,
		saveEpg,
		saveScheduleSlots,
		setBumpers,
		setChannelAccess,
		setTimeshift,
		setWatermark,
		simulateChannel,
		skipCurrent,
		templateSlots,
		toInput,
		timezones,
		updateChannel,
		uploadLogo,
		watermarkProblem,
		type AdminChannel,
		type FillerFile,
		type FillerFolder,
		type FillerPreset,
		type HealthIssue,
		type HistoryEntry,
		type PlayoutEntry,
		type Programme,
		type SourceHit,
		type Template,
		type Watermark
	} from '$lib/tv/api';

	const SECTIONS = ['general', 'look', 'schedules', 'ads', 'program', 'quality', 'access', 'epg', 'advanced'] as const;
	type Section = (typeof SECTIONS)[number];
	const SIMPLE: Section[] = ['general', 'look', 'schedules', 'program'];

	const channelId = $derived(page.params.id ?? '');
	let token = $state('');
	let channel = $state<AdminChannel | null>(null);
	let channels = $state<AdminChannel[]>([]);
	let presets = $state<FillerPreset[]>([]);
	let folders = $state<FillerFolder[]>([]);
	let files = $state<FillerFile[]>([]);
	let health = $state<HealthIssue[]>([]);
	let historyList = $state<HistoryEntry[]>([]);
	let loading = $state(true);
	let failed = $state(false);
	let section = $state<Section>('general');
	let mode = $state<'simple' | 'advanced'>('simple');
	let inspector = $state(true);
	let busy = $state(false);
	let errorKey = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let confirming = $state<string | null>(null);

	let draft = $state<StudioDraft>(emptyDraft());
	let saved = $state('');
	const undo = new History<StudioDraft>();
	let historyTick = $state(0);
	let logoFile = $state<File | null>(null);
	let logoPreview = $state<string | null>(null);
	let removeLogo = $state(false);
	let logoVersion = $state(0);
	const dirty = $derived(JSON.stringify(draft) !== saved || logoFile !== null || removeLogo);
	const bumpProblem = $derived(bumpersProblem(draft.bumpers));
	const wmProblem = $derived(watermarkProblem(draft.watermark as Watermark));
	const zones = timezones();

	function emptyDraft(): StudioDraft {
		return {
			name: '',
			number: '',
			group_title: '',
			enabled: true,
			timezone: 'Europe/Warsaw',
			quality: '720p',
			fallback_filler_id: null,
			keep_running: false,
			watermark: blankWatermark() as StudioDraft['watermark'],
			bumpers: blankBumpers() as StudioDraft['bumpers'],
			timeshift_of: null,
			timeshift_minutes: 60,
			access_mode: 'all',
			access_users: [],
			access_min_age: null,
			epg_title: '',
			epg_description: ''
		};
	}

	function draftOf(c: AdminChannel, epg: { title?: string | null; description?: string | null }): StudioDraft {
		return {
			name: c.name,
			number: c.number,
			group_title: c.group_title ?? '',
			enabled: c.enabled,
			timezone: c.timezone,
			quality: c.quality,
			fallback_filler_id: c.fallback_filler_id ?? null,
			keep_running: c.keep_running,
			watermark: { ...c.watermark },
			bumpers: { ...c.bumpers, next_up_video_id: c.bumpers.next_up_video_id ?? null, ident_preset_id: c.bumpers.ident_preset_id ?? null, ident_rules: c.bumpers.ident_rules ?? [] },
			timeshift_of: c.timeshift_of ?? null,
			timeshift_minutes: c.timeshift_minutes,
			access_mode: c.access.allowed_users ? 'some' : 'all',
			access_users: c.access.allowed_users ?? [],
			access_min_age: c.access.min_age ?? null,
			epg_title: epg.title ?? '',
			epg_description: epg.description ?? ''
		};
	}

	let accounts = $state<Account[]>([]);
	$effect(() => {
		if (section !== 'access' || !token || accounts.length > 0) return;
		accountRequest<Account[]>(token, '/api/admin/users')
			.then((list) => (accounts = list))
			.catch(() => (errorKey = 'admin.load_failed'));
	});
	function toggleAccess(id: string, on: boolean) {
		change((d) => (d.access_users = on ? [...d.access_users, id] : d.access_users.filter((u) => u !== id)));
	}

	const modeKey = () => `lisek.studio.mode.${page.data.user?.username ?? ''}`;

	async function loadFillers() {
		[presets, folders, files] = await Promise.all([
			fetchPresets(token).catch(() => presets),
			fetchFolders(token).catch(() => folders),
			fetchAllFiles(token).catch(() => files)
		]);
	}

	async function refreshSide() {
		[health, historyList] = await Promise.all([fetchHealth(token, channelId).catch(() => health), fetchHistory(token, channelId).catch(() => historyList)]);
	}

	async function load() {
		loading = true;
		failed = false;
		try {
			const [list, epg] = await Promise.all([fetchChannels(token), fetchEpg(token, channelId)]);
			channels = list;
			channel = list.find((c) => c.id === channelId) ?? null;
			if (!channel) {
				failed = true;
				return;
			}
			draft = draftOf(channel, epg);
			saved = JSON.stringify(draft);
			await Promise.all([loadFillers(), refreshSide()]);
			void refreshProgram();
		} catch {
			failed = true;
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		try {
			const stored = localStorage.getItem(modeKey());
			if (stored === 'simple' || stored === 'advanced') mode = stored;
		} catch {
			/* default */
		}
		const hash = location.hash.slice(1);
		if ((SECTIONS as readonly string[]).includes(hash)) section = hash as Section;
		void load();
		const leave = (event: BeforeUnloadEvent) => {
			if (dirty) event.preventDefault();
		};
		window.addEventListener('beforeunload', leave);
		return () => window.removeEventListener('beforeunload', leave);
	});

	// Faza 47: unsaved changes: a new version waits for a click.
	$effect(() => (dirty ? holdBusy('unsaved') : undefined));

	beforeNavigate((nav) => {
		if (dirty && !confirm(t('tv_admin.studio.leave_unsaved'))) nav.cancel();
	});

	function setMode(next: 'simple' | 'advanced') {
		mode = next;
		if (next === 'simple' && !SIMPLE.includes(section)) section = 'general';
		try {
			localStorage.setItem(modeKey(), next);
		} catch {
			/* not remembered */
		}
	}

	function go(next: Section) {
		if (mode === 'simple' && !SIMPLE.includes(next)) setMode('advanced');
		section = next;
		history.replaceState(history.state, '', `#${next}`);
	}

	/** Every change of the draft goes through here (undo/redo). */
	function change(update: (d: StudioDraft) => void) {
		undo.push($state.snapshot(draft) as StudioDraft);
		const next = structuredClone($state.snapshot(draft)) as StudioDraft;
		update(next);
		draft = next;
		historyTick++;
	}

	function doUndo() {
		const prev = undo.undo($state.snapshot(draft) as StudioDraft);
		if (prev) draft = prev;
		historyTick++;
	}

	function doRedo() {
		const next = undo.redo($state.snapshot(draft) as StudioDraft);
		if (next) draft = next;
		historyTick++;
	}

	function setLogo(file: File | null) {
		if (logoPreview) URL.revokeObjectURL(logoPreview);
		logoFile = file;
		logoPreview = file ? URL.createObjectURL(file) : null;
		if (file) removeLogo = false;
	}

	const logoSrc = $derived(logoPreview ?? (channel?.has_logo && !removeLogo ? logoUrl(channel.id, token, logoVersion) : null));

	async function save() {
		if (!channel || busy || bumpProblem || wmProblem || !draft.name.trim()) return;
		busy = true;
		errorKey = null;
		notice = null;
		try {
			const before = JSON.parse(saved) as StudioDraft;
			const body = {
				name: draft.name.trim(),
				number: draft.number.trim(),
				group_title: draft.group_title.trim() || null,
				enabled: draft.enabled,
				timezone: draft.timezone,
				quality: draft.quality,
				fallback_filler_id: draft.fallback_filler_id,
				keep_running: draft.keep_running
			};
			await updateChannel(token, channel.id, body);
			if (logoFile) await uploadLogo(token, channel.id, logoFile);
			else if (removeLogo && channel.has_logo) await deleteLogo(token, channel.id);
			await setWatermark(token, channel.id, draft.watermark as Watermark);
			await setBumpers(token, channel.id, { ...draft.bumpers, next_up_template: draft.bumpers.next_up_template.trim() });
			await setTimeshift(token, channel.id, draft.timeshift_of, Math.round(draft.timeshift_minutes));
			await setChannelAccess(token, channel.id, {
				allowed_users: draft.access_mode === 'some' ? $state.snapshot(draft.access_users) : null,
				min_age: draft.access_min_age
			});
			await saveEpg(token, channel.id, { title: draft.epg_title.trim() || null, description: draft.epg_description.trim() || null });
			const changed = diffDraft(before, $state.snapshot(draft) as StudioDraft).map((d) => d.field.split('.')[0]);
			const names = [...new Set(changed)].map((f) => t(`tv_admin.studio.field.${f}`)).join(', ');
			await recordHistory(token, channel.id, names ? t('tv_admin.studio.saved_fields', { fields: names }) : t('tv_admin.studio.saved_logo'));
			setLogo(null);
			removeLogo = false;
			logoVersion++;
			notice = 'tv_admin.studio.saved';
			await load();
		} catch (error) {
			const code = errorCode(error);
			errorKey = code === 'number_taken' ? 'tv_admin.errors.number_taken' : code === 'invalid_template' ? 'tv_admin.studio.template_invalid' : 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	function discard() {
		if (!saved) return;
		change((d) => Object.assign(d, JSON.parse(saved)));
		setLogo(null);
		removeLogo = false;
	}

	async function regenerate() {
		if (!channel) return;
		if (confirming !== 'regenerate') {
			confirming = 'regenerate';
			return;
		}
		confirming = null;
		busy = true;
		try {
			await rebuildChannel(token, channel.id, 'reset');
			notice = 'tv_admin.studio.regenerated';
			await Promise.all([refreshProgram(), refreshSide()]);
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	function onKey(event: KeyboardEvent) {
		const mod = event.ctrlKey || event.metaKey;
		if (!mod || section === 'schedules') return;
		if (event.target instanceof HTMLTextAreaElement) return;
		if (event.key.toLowerCase() === 's') {
			event.preventDefault();
			void save();
		} else if (event.key.toLowerCase() === 'z' && !event.shiftKey) {
			event.preventDefault();
			doUndo();
		} else if (event.key.toLowerCase() === 'y' || (event.key.toLowerCase() === 'z' && event.shiftKey)) {
			event.preventDefault();
			doRedo();
		}
	}

	// ---- The programme (72 h), now and next --------------------------------------
	let program = $state<PlayoutEntry[]>([]);
	let programFrom = $state(new Date());
	let picked = $state<PlayoutEntry | null>(null);
	const nowEntry = $derived(program.find((e) => Date.parse(e.starts_at) <= Date.now() && Date.parse(e.ends_at) > Date.now()) ?? null);
	const nextEntry = $derived(program.find((e) => e.kind === 'content' && Date.parse(e.starts_at) > Date.now()) ?? null);

	async function refreshProgram() {
		if (!channelId) return;
		const start = new Date(Math.floor(Date.now() / 3_600_000) * 3_600_000);
		programFrom = start;
		program = await previewChannel(token, channelId, 72).catch(() => []);
	}

	async function skip() {
		if (!channel) return;
		if (confirming !== 'skip') {
			confirming = 'skip';
			return;
		}
		confirming = null;
		try {
			await skipCurrent(token, channel.id);
			notice = 'tv_admin.studio.skipped';
			await refreshProgram();
		} catch {
			errorKey = 'tv_admin.studio.skip_failed';
		}
	}

	// ---- The simulator ---------------------------------------------------------------
	let simulated = $state<PlayoutEntry[] | null>(null);
	let simulating = $state(false);
	let simFrom = $state(new Date());

	async function simulate() {
		if (!channel) return;
		simulating = true;
		const start = new Date((Math.floor(Date.now() / 3_600_000) + 1) * 3_600_000);
		simFrom = start;
		try {
			simulated = await simulateChannel(token, channel.id, 1, start);
		} catch {
			simulated = [];
		} finally {
			simulating = false;
		}
	}

	// ---- EPG templates -------------------------------------------------------------
	let epgPreview = $state<Programme[] | null>(null);
	async function previewTemplates() {
		if (!channel) return;
		try {
			epgPreview = await previewEpg(token, channel.id, { title: draft.epg_title.trim() || null, description: draft.epg_description.trim() || null });
		} catch {
			errorKey = 'tv_admin.studio.template_invalid';
		}
	}

	// ---- History -------------------------------------------------------------------
	async function restore(entry: HistoryEntry) {
		if (!channel) return;
		if (confirming !== `restore:${entry.id}`) {
			confirming = `restore:${entry.id}`;
			return;
		}
		confirming = null;
		busy = true;
		try {
			await restoreHistory(token, channel.id, entry.id);
			notice = 'tv_admin.studio.restored';
			await load();
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	async function onSchedulesSaved(summary: string) {
		if (!channel) return;
		await recordHistory(token, channel.id, summary).catch(() => undefined);
		await Promise.all([refreshSide(), refreshProgram()]);
	}

	// ---- Simple mode ---------------------------------------------------------------
	let simpleSource = $state<SourceHit | null>(null);
	let simpleTemplate = $state<Template>('series_247');
	let adLevel = $state<AdLevel>('normal');
	let currentAds = $state<AdLevel | null>(null);
	let pendingPreset = $state<ChannelPreset | null>(null);

	async function allSlots() {
		const schedules = await fetchSchedules(token, channelId);
		return Promise.all(schedules.map(async (s) => ({ schedule: s, slots: (await fetchScheduleSlots(token, s.id)).map((x) => x) })));
	}

	// Faza 33: the film and series idents ("before the item") of simple mode.
	let identMovie = $state<string | null>(null);
	let identEpisode = $state<string | null>(null);
	let identsNow = $state<{ movie: string | null; episode: string | null } | null>(null);

	$effect(() => {
		if (mode !== 'simple' || !channel || !token) return;
		allSlots()
			.then((list) => {
				const slots = list.flatMap((x) => x.slots);
				currentAds = adLevelOf(slots);
				adLevel = currentAds;
				identsNow = slots.length > 0 ? simpleIdents(slots[0]) : { movie: null, episode: null };
				identMovie = identsNow.movie;
				identEpisode = identsNow.episode;
			})
			.catch(() => (currentAds = null));
	});

	const identSets = $derived(presetsFor(presets, 'pre').filter((p) => isIdentSet(p)));

	async function applySlots(edit: (slots: ReturnType<typeof toInput>[]) => ReturnType<typeof toInput>[], summary: string, done: string) {
		busy = true;
		try {
			for (const { schedule, slots } of await allSlots()) {
				if (slots.length === 0) continue;
				await saveScheduleSlots(token, schedule.id, edit(slots.map((s) => toInput(s))));
			}
			await rebuildChannel(token, channelId, 'refresh').catch(() => undefined);
			await recordHistory(token, channelId, summary).catch(() => undefined);
			notice = done;
			await Promise.all([refreshSide(), refreshProgram()]);
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	async function applySimpleIdents() {
		await applySlots((slots) => slots.map((s) => withSimpleIdents(s, identMovie, identEpisode, presets)), t('tv_admin.studio.history_idents'), 'tv_admin.studio.idents_applied');
		identsNow = { movie: identMovie, episode: identEpisode };
	}

	let splitResult = $state<number | null>(null);
	async function splitAllIdents() {
		let changed = 0;
		let possible = true;
		await applySlots(
			(slots) => {
				const out = splitIdents(slots, presets);
				if (!out) {
					possible = false;
					return slots;
				}
				changed += out.changed;
				return out.slots;
			},
			t('tv_admin.studio.history_split'),
			'tv_admin.studio.split_done'
		);
		splitResult = possible ? changed : -1;
	}

	/** The default sets of ads (created when there are none yet). */
	async function adSets(): Promise<{ post: string | null; mid: string | null; ident: string | null }> {
		let list = presets;
		if (!list.some((p) => p.kind === 'post')) {
			await createDefaultPresets(token);
			await loadFillers();
			list = presets;
		}
		const pick = (kind: string) => list.find((p) => p.kind === kind)?.id ?? null;
		return { post: pick('post'), mid: pick('mid'), ident: pick('ident') };
	}

	async function applyAdLevel(level: AdLevel) {
		busy = true;
		try {
			const sets = await adSets();
			for (const { schedule, slots } of await allSlots()) {
				if (slots.length === 0) continue;
				await saveScheduleSlots(token, schedule.id, slots.map((s) => ({ ...toInput(s), ...adFields(level, sets) })));
			}
			currentAds = level;
			await rebuildChannel(token, channelId, 'refresh').catch(() => undefined);
			await recordHistory(token, channelId, t('tv_admin.studio.history_ads', { level: t(`tv_admin.studio.ads.${level}`) })).catch(() => undefined);
			notice = 'tv_admin.studio.ads_applied';
			await Promise.all([refreshSide(), refreshProgram()]);
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	async function applyProgram() {
		if (!simpleSource) return;
		if (confirming !== 'program') {
			confirming = 'program';
			return;
		}
		confirming = null;
		busy = true;
		try {
			const sets = await adSets();
			const schedules = await fetchSchedules(token, channelId);
			const target = schedules.find((s) => s.is_default) ?? schedules[0];
			const slots = templateSlots(simpleTemplate, simpleSource, { post: null, mid: null }).map((s) => ({ ...s, ...adFields(adLevel, sets) }));
			await saveScheduleSlots(token, target.id, slots);
			await rebuildChannel(token, channelId, 'reset').catch(() => undefined);
			await recordHistory(token, channelId, t('tv_admin.studio.history_program', { title: simpleSource.title })).catch(() => undefined);
			notice = 'tv_admin.studio.program_applied';
			simpleSource = null;
			await Promise.all([refreshSide(), refreshProgram()]);
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	const presetIdent = $derived(presets.find((p) => p.kind === 'ident')?.id ?? null);
	const presetPreview = $derived.by(() => {
		if (!pendingPreset) return null;
		const p = presetChanges(pendingPreset, presetIdent);
		const after = { ...structuredClone($state.snapshot(draft) as StudioDraft), ...p.draft } as StudioDraft;
		return { ...p, after, diff: diffDraft($state.snapshot(draft) as StudioDraft, after) };
	});

	async function applyPreset() {
		const p = presetPreview;
		if (!p) return;
		change((d) => {
			// A whole-channel preset sets the card and the ident, not the rules by kind.
			const rules = d.bumpers.ident_rules ?? [];
			Object.assign(d, p.draft);
			d.bumpers.ident_rules = rules;
		});
		simpleTemplate = p.template;
		pendingPreset = null;
		await applyAdLevel(p.ads);
		notice = 'tv_admin.studio.preset_applied';
	}

	// ---- Helpers for the markup ------------------------------------------------------
	const clock = (iso: string | null | undefined) => (iso ? new Date(iso).toLocaleTimeString(getLocale(), { hour: '2-digit', minute: '2-digit' }) : '');
	const when = (iso: string) => new Date(iso).toLocaleString(getLocale(), { dateStyle: 'short', timeStyle: 'short' });
	const shiftable = $derived(channels.filter((c) => !c.timeshift_of && c.id !== channelId));
	const errors = $derived(health.filter((h) => h.severity === 'error').length);
	const warnings = $derived(health.filter((h) => h.severity === 'warning').length);
	const cornerClass: Record<string, string> = { top_left: 'top-[4%] left-[4%]', top_right: 'top-[4%] right-[4%]', bottom_left: 'bottom-[4%] left-[4%]', bottom_right: 'bottom-[4%] right-[4%]' };

	async function download() {
		if (!channel) return;
		const data = await exportChannel(token, channel.id);
		const url = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' }));
		const link = document.createElement('a');
		link.href = url;
		link.download = exportFileName(channel.number, channel.name);
		link.click();
		setTimeout(() => URL.revokeObjectURL(url), 10_000);
	}

	async function remove() {
		if (!channel) return;
		if (confirming !== 'delete') {
			confirming = 'delete';
			return;
		}
		await deleteChannel(token, channel.id);
		saved = JSON.stringify(draft);
		await goto(resolve('/admin/tv'));
	}

	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold';
	const label = 'flex flex-col gap-1 text-sm text-neutral-300';
	const button = 'rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim disabled:opacity-50';
	const card = 'rounded-lg border border-white/10 bg-surface/60 p-4';
	/** Keyboard shortcuts shown as tooltips (not translated). */
	const SHORTCUTS: Record<string, string> = { 'Ctrl+Z': 'Ctrl+Z', 'Ctrl+Y': 'Ctrl+Y', 'Ctrl+S': 'Ctrl+S' };
</script>

<svelte:window onkeydown={onKey} />
<svelte:head><title>{channel ? `${channel.number} ${channel.name}` : t('tv_admin.studio.title')} · {t('tv_admin.studio.title')}</title></svelte:head>

<main class="min-h-screen bg-base pt-20">
	{#if loading && !channel}
		<p class="p-6 text-sm text-neutral-400">{t('admin.loading')}</p>
	{:else if failed || !channel}
		<div class="p-6">
			<p class="text-sm text-red-400" role="alert">{t('admin.load_failed')}</p>
			<a href={resolve('/admin/tv')} class="mt-2 inline-flex items-center gap-1 text-sm text-gold"><Icon name="back" class="size-4" />{t('tv_admin.back_to_channels')}</a>
		</div>
	{:else}
		<!-- The top bar -->
		<header class="sticky top-16 z-30 flex flex-wrap items-center gap-2 border-b border-white/10 bg-base/95 px-3 py-2 backdrop-blur md:px-5">
			<a href={resolve('/admin/tv')} class="grid size-8 place-items-center rounded-full text-neutral-300 hover:bg-white/10 hover:text-gold" aria-label={t('tv_admin.back_to_channels')}><Icon name="back" class="size-5" /></a>
			<div class="min-w-0">
				<p class="text-[11px] tracking-wide text-neutral-500 uppercase">{t('tv_admin.studio.title')}</p>
				<h1 class="truncate text-lg font-semibold text-neutral-100"><span class="text-gold">{channel.number}</span> {draft.name || channel.name}</h1>
			</div>
			<div class="ml-2 flex rounded-full bg-white/5 p-0.5 text-xs" role="radiogroup" aria-label={t('tv_admin.studio.mode')}>
				{#each ['simple', 'advanced'] as m (m)}
					<button type="button" role="radio" aria-checked={mode === m} class="rounded-full px-3 py-1 {mode === m ? 'bg-gold text-black' : 'text-neutral-300'}" onclick={() => setMode(m as 'simple' | 'advanced')}>{t(`tv_admin.studio.mode_${m}`)}</button>
				{/each}
			</div>
			<div class="ml-auto flex flex-wrap items-center gap-2">
				{#if dirty}<span class="inline-flex items-center gap-1.5 text-xs text-amber-300" data-testid="unsaved"><span class="size-2 rounded-full bg-amber-300" aria-hidden="true"></span>{t('tv_admin.unsaved')}</span>{/if}
				{#key historyTick}
					<button type="button" class={button} disabled={!undo.canUndo} onclick={doUndo} title={SHORTCUTS['Ctrl+Z']} aria-label={t('tv_admin.studio.undo')}><Icon name="undo" class="size-4" /></button>
					<button type="button" class={button} disabled={!undo.canRedo} onclick={doRedo} title={SHORTCUTS['Ctrl+Y']} aria-label={t('tv_admin.studio.redo')}><Icon name="redo" class="size-4" /></button>
				{/key}
				<button type="button" class={button} disabled={!dirty || busy} onclick={discard}>{t('tv_admin.discard')}</button>
				<a class={button} href={resolve('/live-tv/[channel]', { channel: `tv-${channel.id}` })} target="_blank" rel="noopener">{t('tv_admin.studio.live_preview')}</a>
				<button type="button" class="{button} {confirming === 'regenerate' ? 'border-amber-400 text-amber-300' : ''}" disabled={busy} onclick={regenerate}>
					{confirming === 'regenerate' ? t('tv_admin.studio.regenerate_confirm') : t('tv_admin.studio.regenerate')}
				</button>
				<button type="button" class="rounded-md bg-gold px-4 py-1.5 text-sm font-medium text-black disabled:opacity-50" disabled={!dirty || busy || !!bumpProblem || !!wmProblem || !draft.name.trim()} onclick={save} title={SHORTCUTS['Ctrl+S']}>
					{busy ? t('tv_admin.saving') : t('tv_admin.save')}
				</button>
				<button type="button" class="{button} hidden xl:inline-block" aria-pressed={inspector} onclick={() => (inspector = !inspector)}>{t('tv_admin.studio.inspector')}</button>
			</div>
			{#if errorKey}<p role="alert" class="w-full text-sm text-red-400">{t(errorKey)}</p>{/if}
			{#if notice}<p role="status" class="w-full text-sm text-gold">{t(notice)}</p>{/if}
		</header>

		<!-- Sections as tabs on narrow screens -->
		<div class="border-b border-white/10 px-2 lg:hidden">
			<ScrollTabs class="gap-1" current={section}>
				{#each SECTIONS.filter((s) => mode === 'advanced' || SIMPLE.includes(s)) as s (s)}
					<button type="button" aria-current={section === s ? 'page' : undefined} data-icon={STUDIO_ICONS[s]} class="flex shrink-0 items-center border-b-2 px-3 py-2 text-sm whitespace-nowrap transition-colors {section === s ? 'border-gold text-gold' : 'border-transparent text-neutral-400 hover:text-neutral-200'}" onclick={() => go(s)}><TabLabel icon={STUDIO_ICONS[s]} label={t(`tv_admin.studio.section.${s}`)} /></button>
				{/each}
			</ScrollTabs>
		</div>

		<div class="grid gap-4 p-3 md:p-5 lg:grid-cols-[13rem_minmax(0,1fr)] {inspector ? 'xl:grid-cols-[13rem_minmax(0,1fr)_22rem]' : ''}">
			<!-- Left: sections and status -->
			<aside class="hidden flex-col gap-4 lg:flex">
				<nav aria-label={t('tv_admin.studio.sections')} class="flex flex-col gap-0.5">
					{#each SECTIONS as s (s)}
						{@const hidden = mode === 'simple' && !SIMPLE.includes(s)}
						{#if !hidden}
							<button type="button" aria-current={section === s ? 'page' : undefined} class="flex items-center justify-between rounded-md px-3 py-2 text-left text-sm {section === s ? 'bg-white/10 text-gold' : 'text-neutral-300 hover:bg-white/5'}" onclick={() => go(s)}>
								<TabLabel icon={STUDIO_ICONS[s]} label={t(`tv_admin.studio.section.${s}`)} />
								{#if s === 'schedules' && errors > 0}<span class="rounded-full bg-red-500/30 px-1.5 text-[10px] text-red-200">{errors}</span>{/if}
							</button>
						{/if}
					{/each}
				</nav>
				<div class="{card} text-xs">
					<p class="text-neutral-500 uppercase">{t('tv_admin.studio.now')}</p>
					<p class="mt-1 truncate text-sm text-neutral-100">{nowEntry?.title ?? t('tv_admin.nothing_planned')}</p>
					{#if nowEntry}<p class="text-neutral-400">{clock(nowEntry.starts_at)}–{clock(nowEntry.ends_at)}</p>{/if}
					<p class="mt-2 text-neutral-500 uppercase">{t('tv_admin.studio.next')}</p>
					<p class="truncate text-neutral-200">{nextEntry ? `${clock(nextEntry.starts_at)} ${nextEntry.title}` : '–'}</p>
					<p class="mt-2 text-neutral-500 uppercase">{t('tv_admin.studio.session')}</p>
					<p class="text-neutral-200">{channel.streaming ? t('tv_admin.status_streaming', { count: channel.viewers }) : t('tv_admin.studio.idle')}</p>
					<p class="mt-2 {errors > 0 ? 'text-red-300' : warnings > 0 ? 'text-amber-300' : 'text-emerald-300'}">{errors > 0 || warnings > 0 ? t('tv_admin.studio.health_counts', { errors, warnings }) : t('tv_admin.studio.healthy')}</p>
				</div>
			</aside>

			<!-- Middle: the open section -->
			<section class="min-w-0" aria-label={t(`tv_admin.studio.section.${section}`)}>
				{#if section === 'general'}
					{#if mode === 'simple'}
						<div class="{card} flex flex-col gap-4" data-testid="simple-mode">
							<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.studio.simple_title')}</h2>
							<div class="grid gap-3 sm:grid-cols-2">
								<label class={label}>{t('tv_admin.field_name')}<input class={field} maxlength="100" value={draft.name} oninput={(e) => change((d) => (d.name = e.currentTarget.value))} /></label>
								<label class={label}>{t('tv_admin.field_number')}<input class={field} maxlength="8" inputmode="decimal" value={draft.number} oninput={(e) => change((d) => (d.number = e.currentTarget.value))} /></label>
							</div>
							<div>
								<p class="text-sm font-medium text-neutral-200">{t('tv_admin.studio.what_plays')}</p>
								<div class="mt-2 grid gap-3 lg:grid-cols-2">
									<div>
										<SourceSearch {token} onpick={(hit) => (simpleSource = hit)} />
										{#if simpleSource}<p class="mt-1 text-sm text-gold">{t('tv_admin.wizard_chosen', { title: simpleSource.title })}</p>{/if}
									</div>
									<div class="flex flex-col gap-2">
										<p class="text-sm text-neutral-300">{t('tv_admin.studio.how_plays')}</p>
										{#each TEMPLATES as tpl (tpl)}
											<label class="flex items-start gap-2 text-sm"><input type="radio" name="simple-template" value={tpl} bind:group={simpleTemplate} /><span><span class="text-neutral-100">{t(`tv_admin.template.${tpl}.name`)}</span><span class="block text-xs text-neutral-500">{t(`tv_admin.template.${tpl}.hint`)}</span></span></label>
										{/each}
									</div>
								</div>
								<button type="button" class="mt-3 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black disabled:opacity-50" disabled={!simpleSource || busy} onclick={applyProgram}>
									{confirming === 'program' ? t('tv_admin.studio.program_confirm') : t('tv_admin.studio.program_apply')}
								</button>
							</div>
							<div>
								<p class="text-sm font-medium text-neutral-200">{t('tv_admin.studio.ads_label')}</p>
								<div class="mt-2 flex flex-wrap gap-2" role="radiogroup" aria-label={t('tv_admin.studio.ads_label')}>
									{#each AD_LEVELS as level (level)}
										<button type="button" role="radio" aria-checked={adLevel === level} class="rounded-full px-3 py-1 text-sm {adLevel === level ? 'bg-gold text-black' : 'bg-white/5 text-neutral-300 hover:bg-white/10'}" onclick={() => (adLevel = level)}>{t(`tv_admin.studio.ads.${level}`)}</button>
									{/each}
									<button type="button" class={button} disabled={busy || adLevel === currentAds} onclick={() => applyAdLevel(adLevel)}>{t('tv_admin.studio.ads_apply')}</button>
								</div>
								{#if currentAds}<p class="mt-1 text-xs text-neutral-500">{t('tv_admin.studio.ads_now', { level: t(`tv_admin.studio.ads.${currentAds}`) })}</p>{/if}
							</div>
							<label class="flex items-center gap-2 text-sm text-neutral-300">
								<input type="checkbox" checked={!!draft.bumpers.ident_preset_id} onchange={(e) => { const on = e.currentTarget.checked; change((d) => (d.bumpers.ident_preset_id = on ? presetIdent : null)); }} />
								{t('tv_admin.studio.idents_on')}
								{#if !presetIdent}<span class="text-xs text-amber-300">{t('tv_admin.filler_state.no_sets')}</span>{/if}
							</label>
							<div class="grid gap-3 sm:grid-cols-[1fr_1fr_auto] sm:items-end" data-testid="simple-idents">
								{#each [['movie', identMovie, (v: string | null) => (identMovie = v)], ['episode', identEpisode, (v: string | null) => (identEpisode = v)]] as const as [kind, current, set] (kind)}
									{@const chosen = presets.find((p) => p.id === current)}
									<label class="flex flex-col gap-1 text-sm text-neutral-300">
										<span class="flex items-center gap-2"><span class="size-3 rounded-full ring-1 ring-white/20" style:background-color={chosen ? presetColor(chosen) : 'transparent'} aria-hidden="true"></span>{t(`tv_admin.studio.ident_for.${kind}`)}</span>
										<select class={field} value={current ?? ''} onchange={(e) => set(e.currentTarget.value || null)}>
											<option value="">{t('tv_admin.rules.nothing')}</option>
											{#each identSets as p (p.id)}<option value={p.id}>{p.icon ? `${p.icon} ` : ''}{p.name} · {t(`tv_admin.sets.for.${p.content_kind ?? 'all'}`)}</option>{/each}
										</select>
									</label>
								{/each}
								<button type="button" class={button} disabled={busy || (identsNow?.movie === identMovie && identsNow?.episode === identEpisode)} onclick={applySimpleIdents}>{t('tv_admin.studio.idents_apply')}</button>
								<p class="text-xs text-neutral-500 sm:col-span-3">{t('tv_admin.studio.idents_hint')}</p>
							</div>
							<div>
								<p class="text-sm font-medium text-neutral-200">{t('tv_admin.studio.presets')}</p>
								<div class="mt-2 grid gap-2 sm:grid-cols-2 xl:grid-cols-4">
									{#each CHANNEL_PRESETS as p (p)}
										<button type="button" class="rounded-lg border p-3 text-left {pendingPreset === p ? 'border-gold bg-white/10' : 'border-white/10 hover:border-gold-dim'}" onclick={() => (pendingPreset = p)}>
											<span class="block font-medium text-neutral-100">{t(`tv_admin.studio.preset.${p}.name`)}</span>
											<span class="mt-1 block text-xs text-neutral-400">{t(`tv_admin.studio.preset.${p}.hint`)}</span>
										</button>
									{/each}
								</div>
								{#if presetPreview}
									<div class="mt-3 rounded-md border border-gold/40 bg-gold/5 p-3 text-sm" data-testid="preset-preview">
										<p class="font-medium text-neutral-100">{t('tv_admin.studio.preset_preview')}</p>
										<ul class="mt-1 list-inside list-disc text-xs text-neutral-300">
											<li>{t('tv_admin.studio.preset_ads', { level: t(`tv_admin.studio.ads.${presetPreview.ads}`) })}</li>
											{#each presetPreview.diff as d (d.field)}<li>{t(`tv_admin.studio.field.${d.field.split('.')[0]}`)} · {d.field.split('.').slice(1).join('.') || ''}: {d.from || '–'} <Icon name="chevron_right" class="inline size-3.5 align-[-2px]" /> {d.to || '–'}</li>{/each}
										</ul>
										<div class="mt-2 flex gap-2">
											<button type="button" class="rounded-md bg-gold px-3 py-1.5 text-sm font-medium text-black disabled:opacity-50" disabled={busy} onclick={applyPreset}>{t('tv_admin.studio.preset_apply')}</button>
											<button type="button" class={button} onclick={() => (pendingPreset = null)}>{t('tv_admin.cancel')}</button>
										</div>
										<p class="mt-1 text-xs text-neutral-500">{t('tv_admin.studio.preset_save_hint')}</p>
									</div>
								{/if}
							</div>
						</div>
					{:else}
						<div class="{card} grid gap-4 sm:grid-cols-2">
							<label class={label}>{t('tv_admin.field_name')}<input class={field} maxlength="100" value={draft.name} oninput={(e) => change((d) => (d.name = e.currentTarget.value))} /></label>
							<label class={label}>{t('tv_admin.field_number')}<input class={field} maxlength="8" inputmode="decimal" value={draft.number} oninput={(e) => change((d) => (d.number = e.currentTarget.value))} /></label>
							<label class={label}>{t('tv_admin.field_group')}<input class={field} maxlength="100" value={draft.group_title} oninput={(e) => change((d) => (d.group_title = e.currentTarget.value))} /></label>
							<label class={label}>
								{t('tv_admin.field_timezone')}
								<select class={field} value={draft.timezone} onchange={(e) => change((d) => (d.timezone = e.currentTarget.value))}>
									{#each zones as zone (zone)}<option value={zone}>{zone}</option>{/each}
								</select>
								<span class="text-xs text-neutral-500">{t('tv_admin.timezone_hint')}</span>
							</label>
							<div class="sm:col-span-2">
								<FillerPicker label={t('tv_admin.field_fallback')} kind="fallback" value={draft.fallback_filler_id} {presets} {folders} {files} {token} noneLabel={t('tv_admin.fallback_none')} onchange={(id) => change((d) => (d.fallback_filler_id = id))} oncreated={loadFillers} />
								<p class="mt-1 text-xs text-neutral-500">{t('tv_admin.fallback_hint')}</p>
							</div>
						</div>
					{/if}
				{:else if section === 'look'}
					<div class="{card} flex flex-col gap-4">
						<div class="flex flex-wrap items-center gap-3 text-sm text-neutral-300">
							<span>{t('tv_admin.field_logo')}</span>
							{#if logoSrc}<img src={logoSrc} alt={t('tv_admin.logo_alt')} class="h-12 max-w-32 rounded bg-white/5 object-contain p-1" />{/if}
							{#if channel.has_logo && !removeLogo && !logoFile}<button type="button" class={button} onclick={() => (removeLogo = true)}>{t('tv_admin.logo_remove')}</button>{/if}
							<input type="file" accept="image/png,image/jpeg,image/webp,image/gif" aria-label={t('tv_admin.logo_choose')} onchange={(e) => setLogo(e.currentTarget.files?.[0] ?? null)} />
						</div>
						<WatermarkEditor bind:value={() => draft.watermark as Watermark, (v) => change((d) => (d.watermark = { ...v }))} {logoSrc} />
						{#if wmProblem}<p class="text-xs text-red-400">{t(wmProblem)}</p>{/if}
					</div>
				{:else if section === 'schedules'}
					<ScheduleEditor {channelId} embedded onsaved={onSchedulesSaved} />
				{:else if section === 'ads'}
					<div class="flex flex-col gap-4">
						<div class="{card} grid gap-3 sm:grid-cols-2">
							<h2 class="text-lg font-semibold text-neutral-100 sm:col-span-2">{t('tv_admin.bumpers_title')}</h2>
							<p class="text-xs text-neutral-500 sm:col-span-2">{t('tv_admin.bumpers_hint')}</p>
							<label class={label}>{t('tv_admin.next_up_seconds')}<input type="number" min="0" max="30" class={field} value={draft.bumpers.next_up_seconds} oninput={(e) => change((d) => (d.bumpers.next_up_seconds = Math.round(Number(e.currentTarget.value))))} /></label>
							<label class={label}>{t('tv_admin.next_up_template')}<input class={field} maxlength="120" value={draft.bumpers.next_up_template} oninput={(e) => change((d) => (d.bumpers.next_up_template = e.currentTarget.value))} /></label>
							<label class={label}>{t('tv_admin.next_up_background')}<input type="color" class="h-9 w-full rounded-md border border-neutral-700 bg-black" value={draft.bumpers.next_up_background} onchange={(e) => change((d) => (d.bumpers.next_up_background = e.currentTarget.value))} /></label>
							<label class={label}>{t('tv_admin.next_up_color')}<input type="color" class="h-9 w-full rounded-md border border-neutral-700 bg-black" value={draft.bumpers.next_up_color} onchange={(e) => change((d) => (d.bumpers.next_up_color = e.currentTarget.value))} /></label>
							<label class={label}>
								{t('tv_admin.next_up_video')}
								<select class={field} value={draft.bumpers.next_up_video_id ?? ''} onchange={(e) => change((d) => (d.bumpers.next_up_video_id = e.currentTarget.value || null))}>
									<option value="">{t('tv_admin.next_up_video_none')}</option>
									{#each files as f (f.id)}<option value={f.id}>{f.path}</option>{/each}
								</select>
							</label>
							<div class="flex aspect-[16/5] items-center justify-center rounded-md px-3 text-center text-sm font-medium" style:background-color={draft.bumpers.next_up_background} style:color={draft.bumpers.next_up_color}>
								{nextUpText(draft.bumpers.next_up_template, t('tv_admin.next_up_sample'))}
							</div>
							<FillerPicker label={t('tv_admin.ident_preset')} kind="ident" value={draft.bumpers.ident_preset_id} {presets} {folders} {files} {token} noneLabel={t('tv_admin.ident_none')} onchange={(id) => change((d) => (d.bumpers.ident_preset_id = id))} oncreated={loadFillers} />
							<label class={label}>{t('tv_admin.ident_every')}<input type="number" min="5" max="720" class={field} value={draft.bumpers.ident_every_minutes} oninput={(e) => change((d) => (d.bumpers.ident_every_minutes = Math.round(Number(e.currentTarget.value))))} /></label>
							<div class="sm:col-span-2">
								<RulesEditor rules={draft.bumpers.ident_rules ?? []} {presets} positions={['ident']} onchange={(next) => change((d) => (d.bumpers.ident_rules = next))} />
							</div>
							{#if bumpProblem}<p class="text-xs text-red-400 sm:col-span-2">{t(bumpProblem)}</p>{/if}
						</div>
						<div class="{card} flex flex-col gap-2" data-testid="split-idents">
							<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.studio.split_title')}</h2>
							<p class="text-xs text-neutral-500">{t('tv_admin.studio.split_hint')}</p>
							<div><button type="button" class={button} disabled={busy} onclick={splitAllIdents}>{t('tv_admin.studio.split_button')}</button></div>
							{#if splitResult === -1}<p class="text-xs text-amber-300">{t('tv_admin.studio.split_missing')}</p>{:else if splitResult !== null}<p class="text-xs text-neutral-300">{t('tv_admin.studio.split_count', { count: splitResult })}</p>{/if}
						</div>
						<div class={card}>
							<div class="flex flex-wrap items-center justify-between gap-2">
								<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.studio.sets')}</h2>
								<a href={resolve('/admin/tv/fillers')} class={button}>{t('tv_admin.go_fillers')}</a>
							</div>
							<p class="mt-1 text-xs text-neutral-500">{t('tv_admin.studio.sets_hint')}</p>
							<ul class="mt-2 grid gap-2 sm:grid-cols-2">
								{#each presets as p (p.id)}
									<li class="flex items-center gap-2 rounded-md border border-white/10 px-3 py-2 text-sm">
										<span class="size-3 shrink-0 rounded-full" style:background-color={presetColor(p)} aria-hidden="true"></span>
										<span class="text-neutral-100">{p.icon ? `${p.icon} ` : ''}{p.name}</span>
										<span class="text-xs text-neutral-400">{t(`tv_admin.sets.for.${p.content_kind ?? 'all'}`)}</span>
										<span class="ml-2 text-xs text-neutral-500">{t(`tv_admin.preset_kinds.${p.kind}`)}</span>
									</li>
								{:else}
									<li class="text-sm text-amber-300">{t('tv_admin.no_presets_hint')}</li>
								{/each}
							</ul>
						</div>
						<div class={card}>
							<div class="flex flex-wrap items-center justify-between gap-2">
								<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.studio.simulator')}</h2>
								<button type="button" class={button} disabled={simulating} onclick={simulate}>{simulating ? t('tv_admin.studio.simulating') : t('tv_admin.studio.simulate')}</button>
							</div>
							<p class="mt-1 text-xs text-neutral-500">{t('tv_admin.studio.simulator_hint')}</p>
							{#if simulated}
								<div class="mt-3"><ProgramTimeline entries={simulated} from={simFrom} hours={1} rowHours={1} {presets} onselect={(e) => (picked = e)} selected={picked} /></div>
								<ol class="mt-3 max-h-72 overflow-y-auto text-xs">
									{#each simulated as e (e.starts_at + e.kind + e.title)}
										<li class="flex items-center gap-3 border-b border-white/5 py-1"><span class="w-24 text-neutral-500 tabular-nums">{clock(e.starts_at)}–{clock(e.ends_at)}</span>{#if e.preset_id}{@const set = presets.find((p) => p.id === e.preset_id)}<span class="size-2.5 shrink-0 rounded-full" style:background-color={presetColor(set)} title={set?.name ?? ''}></span>{/if}<span class="w-24 text-neutral-400">{t(`tv_admin.entry_kind.${e.kind}`)}</span><span class="min-w-0 flex-1 truncate text-neutral-100">{e.title}</span></li>
									{/each}
								</ol>
							{/if}
						</div>
					</div>
				{:else if section === 'program'}
					<div class={card}>
						<div class="flex flex-wrap items-center justify-between gap-2">
							<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.studio.program')}</h2>
							<div class="flex gap-2">
								<button type="button" class={button} onclick={refreshProgram}>{t('tv_admin.studio.refresh')}</button>
								<button type="button" class="{button} {confirming === 'skip' ? 'border-amber-400 text-amber-300' : ''}" disabled={!nowEntry} onclick={skip}>{confirming === 'skip' ? t('tv_admin.studio.skip_confirm') : t('tv_admin.studio.skip')}</button>
							</div>
						</div>
						<div class="mt-3"><ProgramTimeline entries={program} from={programFrom} hours={72} {presets} onselect={(e) => (picked = e)} selected={picked} /></div>
					</div>
				{:else if section === 'quality'}
					<div class="{card} grid gap-4 sm:grid-cols-2">
						<label class={label}>
							{t('tv_admin.field_quality')}
							<select class={field} value={draft.quality} onchange={(e) => change((d) => (d.quality = e.currentTarget.value))}>
								{#each QUALITIES as q (q)}<option value={q}>{q}</option>{/each}
							</select>
						</label>
						<p class="text-xs text-neutral-500 sm:col-span-2">{t('tv_admin.studio.quality_hint')}</p>
					</div>
				{:else if section === 'access'}
					<div class="{card} flex flex-col gap-3">
						<label class="flex items-center gap-2 text-sm text-neutral-300"><input type="checkbox" checked={draft.enabled} onchange={(e) => { const on = e.currentTarget.checked; change((d) => (d.enabled = on)); }} />{t('tv_admin.field_enabled')}</label>
						<p class="text-xs text-neutral-500">{t('tv_admin.studio.access_hint')}</p>
						<fieldset class="flex flex-col gap-2 border-t border-white/5 pt-3 text-sm text-neutral-300">
							<legend class="sr-only">{t('tv_admin.studio.access_who')}</legend>
							<label class="flex items-center gap-2"><input type="radio" name="access" checked={draft.access_mode === 'all'} onchange={() => change((d) => (d.access_mode = 'all'))} />{t('tv_admin.studio.access_all')}</label>
							<label class="flex items-center gap-2"><input type="radio" name="access" checked={draft.access_mode === 'some'} onchange={() => change((d) => (d.access_mode = 'some'))} />{t('tv_admin.studio.access_some')}</label>
							{#if draft.access_mode === 'some'}
								<ul class="ml-6 grid max-h-64 gap-1 overflow-y-auto sm:grid-cols-2" data-testid="access-users">
									{#each accounts as account (account.id)}
										<li><label class="flex items-center gap-2"><input type="checkbox" disabled={account.is_admin} checked={account.is_admin || draft.access_users.includes(account.id)} onchange={(e) => toggleAccess(account.id, e.currentTarget.checked)} /><span class="truncate">{account.username}</span>{#if account.is_admin}<span class="text-xs text-neutral-500">{t('accounts.administrator')}</span>{/if}</label></li>
									{/each}
								</ul>
								{#if draft.access_users.length === 0}<p class="ml-6 text-xs text-amber-400">{t('tv_admin.studio.access_admins_only')}</p>{/if}
							{/if}
						</fieldset>
						<label class="{label} max-w-60">
							{t('tv_admin.studio.access_min_age')}
							<select class={field} value={String(draft.access_min_age ?? '')} onchange={(e) => { const v = e.currentTarget.value; change((d) => (d.access_min_age = v === '' ? null : Number(v))); }}>
								<option value="">{t('tv_admin.studio.access_no_age')}</option>
								{#each [7, 12, 13, 16, 18] as age (age)}<option value={String(age)}>{age}+</option>{/each}
							</select>
						</label>
						<p class="text-xs text-neutral-500">{t('tv_admin.studio.access_content_hint')}</p>
					</div>
				{:else if section === 'epg'}
					<div class="flex flex-col gap-4">
						<div class="{card} grid gap-3">
							<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.studio.epg_title')}</h2>
							<label class={label}>{t('tv_admin.studio.epg_title_template')}<input class={field} maxlength="200" placeholder={'{tytuł}[ – S{sezon}E{odc}]'} value={draft.epg_title} oninput={(e) => change((d) => (d.epg_title = e.currentTarget.value))} /></label>
							<label class={label}>{t('tv_admin.studio.epg_description_template')}<input class={field} maxlength="500" placeholder={'[{odcinek}. ]{opis}'} value={draft.epg_description} oninput={(e) => change((d) => (d.epg_description = e.currentTarget.value))} /></label>
							<p class="text-xs text-neutral-500">{t('tv_admin.studio.epg_hint')}</p>
							<button type="button" class="{button} justify-self-start" onclick={previewTemplates}>{t('tv_admin.studio.epg_preview')}</button>
							{#if epgPreview}
								<ol class="text-sm">
									{#each epgPreview as p (p.starts_at)}<li class="border-b border-white/5 py-1"><span class="text-neutral-500 tabular-nums">{clock(p.starts_at)}</span> <span class="text-neutral-100">{p.title}</span>{#if p.description}<span class="block truncate text-xs text-neutral-400">{p.description}</span>{/if}</li>{:else}<li class="text-neutral-500">{t('tv_admin.timeline_empty')}</li>{/each}
								</ol>
							{/if}
						</div>
						<div class="{card} flex flex-wrap items-center gap-2">
							<button type="button" class={button} onclick={download}>{t('tv_admin.export')}</button>
							<a href={resolve('/admin/tv/iptv')} class={button}>{t('tv_admin.studio.iptv_links')}</a>
						</div>
					</div>
				{:else}
					<div class="flex flex-col gap-4">
						<div class="{card} grid gap-3 sm:grid-cols-2">
							<label class="flex items-center gap-2 text-sm text-neutral-300 sm:col-span-2"><input type="checkbox" checked={draft.keep_running} onchange={(e) => { const on = e.currentTarget.checked; change((d) => (d.keep_running = on)); }} />{t('tv_admin.field_keep_running')}</label>
							<label class={label}>
								{t('tv_admin.timeshift_source')}
								<select class={field} value={draft.timeshift_of ?? ''} onchange={(e) => { const v = e.currentTarget.value || null; change((d) => (d.timeshift_of = v)); }}>
									<option value="">{t('tv_admin.timeshift_none')}</option>
									{#each shiftable as other (other.id)}<option value={other.id}>{other.number} {other.name}</option>{/each}
								</select>
							</label>
							{#if draft.timeshift_of}<label class={label}>{t('tv_admin.timeshift_minutes')}<input type="number" min="5" max="1440" step="5" class={field} value={draft.timeshift_minutes} oninput={(e) => change((d) => (d.timeshift_minutes = Number(e.currentTarget.value)))} /></label>{/if}
							<p class="text-xs text-neutral-500 sm:col-span-2">{t('tv_admin.timeshift_hint')}</p>
						</div>
						<div class={card}>
							<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.studio.history')}</h2>
							<ol class="mt-2 flex flex-col">
								{#each historyList as h, i (h.id)}
									<li class="flex flex-wrap items-center gap-3 border-b border-white/5 py-2 text-sm">
										<span class="w-32 text-xs text-neutral-500">{when(h.created_at)}</span>
										<span class="text-xs text-neutral-400">{h.username ?? '–'}</span>
										<span class="min-w-0 flex-1 text-neutral-100">{h.summary}</span>
										{#if i > 0}
											<button type="button" class="{button} {confirming === `restore:${h.id}` ? 'border-amber-400 text-amber-300' : ''}" disabled={busy} onclick={() => restore(h)}>
												{confirming === `restore:${h.id}` ? t('tv_admin.studio.restore_confirm') : t('tv_admin.studio.restore')}
											</button>
										{:else}<span class="text-xs text-gold">{t('tv_admin.studio.current_version')}</span>{/if}
									</li>
								{:else}
									<li class="text-sm text-neutral-500">{t('tv_admin.studio.no_history')}</li>
								{/each}
							</ol>
						</div>
						<div class="{card} border-red-500/30">
							<button type="button" class="rounded-md border px-3 py-1.5 text-sm {confirming === 'delete' ? 'border-red-500 bg-red-500/20 text-red-200' : 'border-red-500/40 text-red-300'}" onclick={remove}>
								{confirming === 'delete' ? t('tv_admin.confirm_delete') : t('tv_admin.studio.delete_channel')}
							</button>
						</div>
					</div>
				{/if}
			</section>

			<!-- Right: the inspector -->
			{#if inspector}
				<aside class="flex flex-col gap-4 xl:sticky xl:top-36 xl:self-start" aria-label={t('tv_admin.studio.inspector')}>
					<div class={card}>
						<p class="mb-2 text-xs text-neutral-500 uppercase">{t('tv_admin.studio.mockup')}</p>
						<div class="relative aspect-video overflow-hidden rounded-md bg-gradient-to-br from-neutral-800 to-neutral-950" data-testid="mockup">
							{#if draft.watermark.enabled && logoSrc}
								<img src={logoSrc} alt="" class="absolute object-contain {cornerClass[draft.watermark.corner] ?? cornerClass.top_right}" style="width: {draft.watermark.size_pct}%; opacity: {draft.watermark.opacity}" />
							{/if}
							<div class="absolute inset-x-[4%] bottom-[6%] rounded bg-black/60 px-2 py-1 text-[11px] text-white">
								<p><span class="text-gold">{t('tv_admin.studio.now')}:</span> {nowEntry?.title ?? '–'}</p>
								<p class="text-neutral-300"><span class="text-gold">{t('tv_admin.studio.next')}:</span> {nextEntry ? `${clock(nextEntry.starts_at)} ${nextEntry.title}` : '–'}</p>
							</div>
						</div>
					</div>
					{#if picked}
						<div class="{card} text-sm">
							<p class="text-xs text-neutral-500 uppercase">{t('tv_admin.studio.selected')}</p>
							<p class="mt-1 text-neutral-100">{picked.title}</p>
							{#if picked.subtitle}<p class="text-neutral-400">{picked.subtitle}</p>{/if}
							<p class="text-xs text-neutral-400">{t(`tv_admin.entry_kind.${picked.kind}`)} · {clock(picked.starts_at)}–{clock(picked.ends_at)}</p>
						</div>
					{/if}
					<div class={card}>
						<div class="flex items-center justify-between">
							<p class="text-xs text-neutral-500 uppercase">{t('tv_admin.studio.health')}</p>
							<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={refreshSide}>{t('tv_admin.studio.refresh')}</button>
						</div>
						<ul class="mt-2 flex flex-col gap-2" data-testid="health">
							{#each health as h, i (i)}
								<li class="rounded-md border px-2 py-1.5 text-xs {h.severity === 'error' ? 'border-red-500/40 text-red-200' : h.severity === 'warning' ? 'border-amber-400/40 text-amber-200' : 'border-white/10 text-neutral-300'}">
									{t(`tv_admin.health.${h.code}`, h.params.kind ? { ...h.params, kind: t(`tv_admin.sets.for.${h.params.kind}`) } : h.params)}
									<button type="button" class="ml-1 text-gold underline" onclick={() => (h.code === 'short_horizon' ? rebuildChannel(token, channelId, 'continue').then(refreshSide) : go(h.section as Section))}>
										{h.code === 'short_horizon' ? t('tv_admin.studio.fix') : t('tv_admin.studio.go_to')}
									</button>
								</li>
							{:else}
								<li class="text-xs text-emerald-300">{t('tv_admin.studio.healthy')}</li>
							{/each}
						</ul>
					</div>
				</aside>
			{/if}
		</div>
	{/if}
</main>
