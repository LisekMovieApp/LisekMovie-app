<!--
  Faza 35 — Content: the most watched / heard / read titles of every kind
  (with covers; a click opens the title's details), the most abandoned
  ones, the longest sessions, completion per kind, genres and years, and
  titles nobody ever played ("dead" items of the libraries).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import StatsCard from '../StatsCard.svelte';
	import RankingList from '../RankingList.svelte';
	import BarList from '../BarList.svelte';
	import TimeChart from '../TimeChart.svelte';
	import { Loader } from '../loader.svelte';
	import { imageUrl, statsGet, type ContentResponse, type Ranked } from '../api';
	import { KIND_ICONS, kindColor } from '../colors';
	import { formatDate, formatDuration, formatHours, formatNumber, formatPercent } from '../format';
	import { categoryLabel, categoryOf, kindLabel } from '../labels';

	let {
		token,
		query,
		onitem
	}: { token: string; query: string; onitem: (category: string, row: Ranked) => void } = $props();

	const data = new Loader<ContentResponse>((qs) => statsGet(token, 'content', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	let cookie = $state<string | null>(null);
	onMount(() => (cookie = getSessionCookieClientSide()));

	const d = $derived(data.data);
	const loading = $derived(data.loading && !d);
	const years = $derived.by(() => {
		const rows = d?.years ?? [];
		return {
			labels: rows.map((y) => y.key),
			series: [
				{
					key: 'years',
					label: t('analytics.time'),
					color: '#bda24d',
					values: rows.map((y) => y.seconds)
				}
			]
		};
	});
</script>

<div class="flex flex-col gap-5">
	{#if loading || data.error}
		<StatsCard
			title={t('analytics.top_titles')}
			{loading}
			error={data.error}
			onretry={data.retry}
			skeleton="list"
		/>
	{:else if d && d.top.length === 0}
		<StatsCard title={t('analytics.top_titles')} empty emptyText={t('analytics.empty_period')} />
	{:else if d}
		<div class="stats-grid grid gap-5">
			{#each d.top as group (group.category)}
				<StatsCard title={categoryLabel(group.category)} subtitle={t('analytics.top_hint')}>
					<RankingList
						rows={group.rows}
						label={categoryLabel(group.category)}
						onselect={(row) => onitem(group.category, row)}
					/>
				</StatsCard>
			{/each}
		</div>
	{/if}

	<div class="grid gap-5 xl:grid-cols-2">
		<StatsCard
			title={t('analytics.most_abandoned')}
			subtitle={t('analytics.most_abandoned_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.abandoned.length === 0}
			skeleton="list"
		>
			<RankingList
				rows={d?.abandoned ?? []}
				metric="abandoned"
				label={t('analytics.most_abandoned')}
				onselect={(row) => onitem(categoryOf(row), row)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.longest')}
			subtitle={t('analytics.longest_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.longest.length === 0}
			skeleton="list"
		>
			<RankingList
				rows={d?.longest ?? []}
				metric="average"
				label={t('analytics.longest')}
				onselect={(row) => onitem(categoryOf(row), row)}
			/>
		</StatsCard>
	</div>

	<div class="grid gap-5 lg:grid-cols-2 2xl:grid-cols-3">
		<StatsCard
			title={t('analytics.completion')}
			subtitle={t('analytics.completion_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.completion.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.completion')}
				share={false}
				items={(d?.completion ?? []).map((c) => ({
					key: c.kind,
					label: kindLabel(c.kind),
					value: c.completed / Math.max(1, c.plays),
					display: t('analytics.completion_row', {
						pct: formatPercent(c.completed / Math.max(1, c.plays)),
						done: formatNumber(c.completed),
						plays: formatNumber(c.plays)
					}),
					sub: t('analytics.abandoned_count', { count: formatNumber(c.abandoned) }),
					color: kindColor(c.kind),
					icon: KIND_ICONS[c.kind]
				}))}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.genres')}
			subtitle={t('analytics.genres_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.genres.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.genres')}
				max={12}
				items={(d?.genres ?? []).map((g) => ({
					key: g.key,
					label: g.key,
					value: g.seconds,
					display: formatDuration(g.seconds),
					sub: t('analytics.titles_count', { count: g.titles })
				}))}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.years')}
			subtitle={t('analytics.years_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.years.length === 0}
			exportable
		>
			<TimeChart
				labels={years.labels}
				series={years.series}
				format={formatDuration}
				axisFormat={formatHours}
				axisUnit={3600}
				title={t('analytics.years')}
				height={200}
			/>
		</StatsCard>
	</div>

	<div class="grid gap-5 xl:grid-cols-3">
		<StatsCard
			class="xl:col-span-2"
			title={t('analytics.unwatched')}
			subtitle={t('analytics.unwatched_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.unwatched.oldest.length === 0}
			emptyText={t('analytics.unwatched_none')}
			skeleton="list"
		>
			<ul class="mb-3 flex flex-wrap gap-2 text-xs">
				{#each d?.unwatched.counts ?? [] as c (c.key)}
					<li
						class="rounded-full bg-white/5 px-2.5 py-1 ring-1 ring-white/10"
						style:color={kindColor(c.key)}
					>
						{kindLabel(c.key)}: {formatNumber(c.sessions)}
					</li>
				{/each}
			</ul>
			<ul class="grid gap-2 sm:grid-cols-2">
				{#each d?.unwatched.oldest ?? [] as u (u.id)}
					{@const src = cookie ? imageUrl(u.image, cookie) : null}
					<li class="flex items-center gap-2.5">
						<span
							class="grid size-9 shrink-0 place-items-center overflow-hidden rounded bg-white/5"
							style:color={kindColor(u.kind)}
						>
							{#if src}<img
									{src}
									alt=""
									class="size-full object-cover"
									loading="lazy"
								/>{:else}<Icon name={KIND_ICONS[u.kind] ?? 'stack'} class="size-4" />{/if}
						</span>
						<span class="min-w-0">
							<span class="block truncate text-sm">{u.title}</span>
							<span class="block truncate text-xs text-neutral-500"
								>{kindLabel(u.kind)} · {t('analytics.added_on', {
									date: formatDate(u.added_at)
								})}</span
							>
						</span>
					</li>
				{/each}
			</ul>
		</StatsCard>
		<StatsCard
			title={t('analytics.games')}
			subtitle={t('analytics.games_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.games.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.games')}
				items={(d?.games ?? []).map((g) => ({
					key: g.game_key,
					label: g.name,
					value: g.rounds,
					display: t('analytics.rounds', { count: formatNumber(g.rounds) }),
					sub: t('analytics.players_best', { players: g.players, best: g.best })
				}))}
			/>
		</StatsCard>
	</div>
</div>
