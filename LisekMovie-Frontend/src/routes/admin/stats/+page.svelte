<!--
  Admin statistics (Faza 13; Faza 35: the analytics dashboard).

  Every kind of content — films, series, concerts (the video player),
  music, audiobooks, e-books (their players and readers), own TV
  channels and IPTV (the viewer registry) — in one dashboard:

  - a sticky filter bar (range with presets, own dates and the
    comparison with the previous period; sources = libraries and own
    channels; accounts with avatars; kinds; systems, devices, browsers,
    play methods; grouping of the charts). Everything is in the URL, so
    a view can be linked and saved ("Saved views");
  - sections in tabs (also in the URL): Overview, Content, Users, When,
    Devices, Apps (Faza 37), Sign-ins (Faza 37), Live TV, Libraries, Server. Each loads its own
    `/api/admin/analytics/<section>` and shows a skeleton, an empty
    message or an error with "Try again";
  - drill-down: a title from any ranking and an account from any list
    open their details in a dialog;
  - alerts (unusual transcoding, accounts gone quiet, idle libraries),
    export (CSV / JSON of the section, PNG of a chart, print / PDF),
    settings (time zone, pseudonyms, retention).

  The previous dashboard's API (`/api/admin/stats/dashboard`) and the
  bots' summary (`/api/stats/summary`) stay as they were.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import ScrollTabs from '$lib/components/ScrollTabs.svelte';
	import TabLabel from '$lib/components/TabLabel.svelte';
	import { STATS_ICONS } from '$lib/admin/tabs';
	import { showToast } from '$lib/toast/toast.svelte';
	import FilterBar from '$lib/stats/FilterBar.svelte';
	import ItemDrill from '$lib/stats/ItemDrill.svelte';
	import UserDrill from '$lib/stats/UserDrill.svelte';
	import SettingsModal from '$lib/stats/SettingsModal.svelte';
	import OverviewSection from '$lib/stats/sections/OverviewSection.svelte';
	import ContentSection from '$lib/stats/sections/ContentSection.svelte';
	import UsersSection from '$lib/stats/sections/UsersSection.svelte';
	import WhenSection from '$lib/stats/sections/WhenSection.svelte';
	import DevicesSection from '$lib/stats/sections/DevicesSection.svelte';
	import AppsSection from '$lib/stats/sections/AppsSection.svelte';
	import LoginsSection from '$lib/stats/sections/LoginsSection.svelte';
	import TvSection from '$lib/stats/sections/TvSection.svelte';
	import LibrarySection from '$lib/stats/sections/LibrarySection.svelte';
	import ServerSection from '$lib/stats/sections/ServerSection.svelte';
	import GamesSection from '$lib/stats/sections/GamesSection.svelte';
	import {
		deleteView,
		downloadExport,
		fetchAlerts,
		fetchOptions,
		fetchViews,
		saveView,
		type Alert,
		type OptionsResponse,
		type Ranked,
		type SavedView,
		type StatsSettings
	} from '$lib/stats/api';
	import { errorKey } from '$lib/stats/loader.svelte';
	import {
		SECTIONS,
		apiQuery,
		parseQuery,
		tabSearch,
		toggle,
		viewQuery,
		viewSearch,
		writeQuery,
		type Section,
		type StatsQuery
	} from '$lib/stats/query';

	let token = $state('');
	let options = $state<OptionsResponse | null>(null);
	let views = $state<SavedView[]>([]);
	let alerts = $state<Alert[]>([]);
	let dismissed = $state<string[]>([]);
	let item = $state<{ category: string; id: string; title: string } | null>(null);
	let user = $state<string | null>(null);
	let settingsOpen = $state(false);
	/** Bumped when the settings change: every section loads again. */
	let version = $state(0);

	const q = $derived(parseQuery(page.url.searchParams));
	const tab = $derived.by((): Section => {
		const value = page.url.searchParams.get('tab');
		return (SECTIONS as readonly string[]).includes(value ?? '') ? (value as Section) : 'overview';
	});
	const query = $derived(apiQuery(q, version ? { v: String(version) } : {}));

	function go(search: string) {
		const options = { keepFocus: true, noScroll: true };
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved path plus the filters
		if (search) void goto(resolve('/admin/stats') + `?${search}`, options);
		else void goto(resolve('/admin/stats'), options);
	}
	function setQuery(next: StatsQuery) {
		go(writeQuery(next, page.url.searchParams).toString());
	}
	function setTab(next: Section) {
		go(tabSearch(page.url.searchParams, next));
	}
	function applyView(view: string) {
		go(viewSearch(view, tab));
	}

	async function loadOptions() {
		try {
			options = await fetchOptions(token);
		} catch {
			options = null;
		}
	}

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void loadOptions();
		fetchViews(token)
			.then((v) => (views = v))
			.catch(() => (views = []));
		fetchAlerts(token)
			.then((a) => (alerts = a))
			.catch(() => (alerts = []));
	});

	async function addView(name: string) {
		try {
			const view = await saveView(token, name, viewQuery(q));
			views = [...views, view];
			showToast('success', t('analytics.view_saved', { name }));
		} catch (e) {
			showToast('error', t(errorKey(e)));
		}
	}
	async function removeView(id: string) {
		try {
			await deleteView(token, id);
			views = views.filter((v) => v.id !== id);
		} catch (e) {
			showToast('error', t(errorKey(e)));
		}
	}
	async function exportSection(format: 'csv' | 'json') {
		const section = tab === 'when' || tab === 'server' ? 'overview' : tab;
		try {
			await downloadExport(token, query, section, format);
		} catch (e) {
			showToast('error', t(errorKey(e)));
		}
	}

	const openItem = (category: string, row: Ranked) =>
		(item = { category, id: row.id, title: row.title ?? '' });
	const openUser = (id: string) => ((item = null), (user = id));
	const filterBy = (
		key: 'platforms' | 'devices' | 'browsers' | 'methods' | 'kinds' | 'apps',
		value: string
	) => setQuery({ ...q, [key]: toggle(q[key], value) });

	const alertText = (a: Alert): string => {
		const v = a.values as Record<string, unknown>;
		if (a.code === 'transcode_spike')
			return t('analytics.alerts.transcode_spike', {
				percent: Number(v.percent),
				before: Number(v.before)
			});
		if (a.code === 'inactive_users') {
			const names =
				(v.users as { username?: string }[] | undefined)?.map((u) => u.username ?? '').join(', ') ??
				'';
			return t('analytics.alerts.inactive_users', {
				count: Number(v.count),
				days: Number(v.days),
				names
			});
		}
		if (a.code === 'idle_library')
			return t('analytics.alerts.idle_library', {
				name: String(v.name ?? ''),
				days: Number(v.days)
			});
		return a.code;
	};
	const shownAlerts = $derived(
		alerts.filter((a) => !dismissed.includes(JSON.stringify(a.values) + a.code))
	);
</script>

<svelte:head><title>{t('analytics.title')} · LisekMovie</title></svelte:head>

<main class="stats-page mx-auto w-full max-w-[160rem] px-4 pb-16 text-white md:px-8">
	<div class="flex flex-wrap items-end justify-between gap-3 pt-8 pb-4">
		<div>
			<h1 class="flex items-center gap-2 text-2xl font-semibold"><Icon name="chart_column" class="size-6 shrink-0 text-gold" />{t('analytics.title')}</h1>
			<p class="mt-1 text-sm text-neutral-400">{t('analytics.hint')}</p>
		</div>
		{#if options}
			<p class="text-xs text-neutral-500">
				{t('analytics.timezone_note', { tz: options.timezone })}{options.settings.anonymize
					? ` · ${t('analytics.anonymized_note')}`
					: ''}
			</p>
		{/if}
	</div>

	<FilterBar
		{q}
		{options}
		{token}
		{views}
		onchange={setQuery}
		onsaveview={addView}
		onapplyview={applyView}
		ondeleteview={removeView}
		onexport={exportSection}
		onsettings={() => (settingsOpen = true)}
	/>

	{#if shownAlerts.length}
		<ul class="mb-5 flex flex-col gap-2" aria-label={t('analytics.alerts_title')}>
			{#each shownAlerts as a (JSON.stringify(a.values) + a.code)}
				<li
					class="flex items-start gap-3 rounded-lg px-4 py-3 text-sm ring-1 {a.level === 'warning'
						? 'bg-amber-500/10 text-amber-100 ring-amber-400/30'
						: 'bg-sky-500/10 text-sky-100 ring-sky-400/20'}"
				>
					<Icon name={a.level === 'warning' ? 'bell' : 'info'} class="mt-0.5 size-4 shrink-0" />
					<span class="flex-1">{alertText(a)}</span>
					<button
						type="button"
						class="no-print text-xs opacity-70 hover:opacity-100"
						aria-label={t('analytics.dismiss')}
						onclick={() => (dismissed = [...dismissed, JSON.stringify(a.values) + a.code])}
					>
						<Icon name="close" class="size-4" />
					</button>
				</li>
			{/each}
		</ul>
	{/if}

	<nav class="no-print mb-5 border-b border-white/10" aria-label={t('analytics.sections')}>
		<ScrollTabs class="gap-1" current={tab}>
			{#each SECTIONS as section (section)}
				<button
					type="button"
					data-icon={STATS_ICONS[section]}
					class="flex shrink-0 items-center border-b-2 px-3 py-2.5 text-sm transition-colors {tab === section
						? 'border-gold text-gold'
						: 'border-transparent text-neutral-400 hover:text-neutral-100'}"
					aria-current={tab === section ? 'page' : undefined}
					onclick={() => setTab(section)}
				>
					<TabLabel icon={STATS_ICONS[section]} label={t(`analytics.tabs.${section}`)} />
				</button>
			{/each}
		</ScrollTabs>
	</nav>

	{#if token}
		{#if tab === 'overview'}
			<OverviewSection
				{token}
				{query}
				{q}
				onuser={openUser}
				onkind={(kind) => filterBy('kinds', kind)}
			/>
		{:else if tab === 'content'}
			<ContentSection {token} {query} onitem={openItem} />
		{:else if tab === 'users'}
			<UsersSection {token} {query} compare={q.compare} onuser={openUser} />
		{:else if tab === 'when'}
			<WhenSection {token} {query} />
		{:else if tab === 'devices'}
			<DevicesSection {token} {query} onfilter={filterBy} />
		{:else if tab === 'apps'}
			<AppsSection {token} {query} onfilter={filterBy} />
		{:else if tab === 'logins'}
			<LoginsSection {token} {q} />
		{:else if tab === 'tv'}
			<TvSection
				{token}
				{query}
				onchannel={(id, _kind, name) => (item = { category: 'channels', id, title: name })}
			/>
		{:else if tab === 'library'}
			<LibrarySection {token} {query} />
		{:else if tab === 'games'}
			<GamesSection {token} {query} onuser={openUser} />
		{:else}
			<ServerSection {token} {query} />
		{/if}
	{/if}
</main>

{#if item}
	<ItemDrill
		{token}
		{query}
		category={item.category}
		id={item.id}
		title={item.title}
		onclose={() => (item = null)}
		onuser={openUser}
	/>
{/if}
{#if user}
	<UserDrill
		{token}
		{query}
		id={user}
		onclose={() => (user = null)}
		onitem={(category, row) => ((user = null), openItem(category, row))}
	/>
{/if}
{#if settingsOpen && options}
	<SettingsModal
		{token}
		settings={options.settings}
		effectiveZone={options.timezone}
		onclose={() => (settingsOpen = false)}
		onsaved={(s: StatsSettings) => {
			showToast('success', t('analytics.settings_saved'));
			void loadOptions();
			if (options) options.settings = s;
			version++;
		}}
	/>
{/if}

<style>
	:global(.stats-page .stats-grid) {
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 22rem), 1fr));
	}
	@media print {
		:global(.no-print),
		:global(nav),
		:global(header.navbar) {
			display: none !important;
		}
		:global(.filter-bar) {
			position: static !important;
			backdrop-filter: none !important;
		}
		:global(.stats-card),
		:global(.kpi) {
			break-inside: avoid;
			background: #111 !important;
		}
		:global(body) {
			background: #000 !important;
		}
	}
</style>
