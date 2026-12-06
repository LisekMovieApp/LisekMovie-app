<!--
  Faza 35 — Overview: key numbers with the change against the previous
  period and sparklines, activity over time by kind, active users
  (DAU / WAU / MAU), who is on now, shares of the kinds, newest sessions.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import KpiCard from '../KpiCard.svelte';
	import StatsCard from '../StatsCard.svelte';
	import TimeChart from '../TimeChart.svelte';
	import BarList from '../BarList.svelte';
	import LiveNow from '../LiveNow.svelte';
	import SessionTable from '../SessionTable.svelte';
	import { Loader } from '../loader.svelte';
	import { statsGet, type OverviewResponse } from '../api';
	import type { components } from '$lib/api/schema';
	import { FAMILIES, FAMILY_COLORS, KIND_ICONS, kindColor, type Family } from '../colors';
	import {
		bucketLabel,
		formatCompact,
		formatDuration,
		formatHours,
		formatNumber,
		formatPercent
	} from '../format';
	import { compareLabel, familyLabel, kindLabel } from '../labels';
	import { buildSeries } from '../charts';
	import type { StatsQuery } from '../query';

	type ItemSession = components['schemas']['ItemSession'];

	let {
		token,
		query,
		q,
		onuser,
		onkind
	}: {
		token: string;
		query: string;
		q: StatsQuery;
		onuser: (id: string) => void;
		onkind: (kind: string) => void;
	} = $props();

	const data = new Loader<OverviewResponse>((qs) => statsGet(token, 'overview', qs));
	const recent = new Loader<ItemSession[]>((qs) => statsGet(token, 'sessions', `${qs}&limit=25`));
	$effect(() => {
		if (!token) return;
		void data.load(query);
		void recent.load(query);
	});

	const d = $derived(data.data);
	const vs = $derived(compareLabel(q));
	const spark = (key: 'seconds' | 'sessions' | 'plays' | 'users') =>
		(d?.days ?? []).map((x) => x[key]);
	const avg = (seconds: number, sessions: number) => (sessions > 0 ? seconds / sessions : 0);
	const chart = $derived.by(() => {
		if (!d) return { labels: [] as string[], series: [] };
		const buckets = d.range.buckets;
		const present = FAMILIES.filter((f) => d.series.some((p) => p.key === f && p.seconds > 0));
		return {
			labels: buckets.map((b) => bucketLabel(b, d.range.granularity)),
			series: buildSeries(
				buckets,
				d.series,
				present,
				familyLabel,
				(k) => FAMILY_COLORS[k as Family]
			)
		};
	});
</script>

<div class="flex flex-col gap-5">
	<div class="grid grid-cols-2 gap-3 md:grid-cols-4 2xl:grid-cols-7">
		<KpiCard
			label={t('analytics.kpi.time')}
			value={formatDuration(d?.kpis.seconds)}
			current={d?.kpis.seconds ?? 0}
			previous={q.compare ? (d?.previous.seconds ?? 0) : null}
			spark={spark('seconds')}
			compareLabel={vs}
			loading={data.loading && !d}
		/>
		<KpiCard
			label={t('analytics.kpi.sessions')}
			value={formatCompact(d?.kpis.sessions)}
			current={d?.kpis.sessions ?? 0}
			previous={q.compare ? (d?.previous.sessions ?? 0) : null}
			spark={spark('sessions')}
			color="#4fb3a9"
			compareLabel={vs}
			loading={data.loading && !d}
		/>
		<KpiCard
			label={t('analytics.kpi.plays')}
			value={formatCompact(d?.kpis.plays)}
			current={d?.kpis.plays ?? 0}
			previous={q.compare ? (d?.previous.plays ?? 0) : null}
			spark={spark('plays')}
			color="#5b9be0"
			compareLabel={vs}
			hint={t('analytics.kpi.plays_hint')}
			loading={data.loading && !d}
		/>
		<KpiCard
			label={t('analytics.kpi.users')}
			value={formatNumber(d?.kpis.users)}
			current={d?.kpis.users ?? 0}
			previous={q.compare ? (d?.previous.users ?? 0) : null}
			spark={spark('users')}
			color="#b07cd8"
			compareLabel={vs}
			loading={data.loading && !d}
		/>
		<KpiCard
			label={t('analytics.kpi.avg_session')}
			value={formatDuration(avg(d?.kpis.seconds ?? 0, d?.kpis.sessions ?? 0))}
			current={avg(d?.kpis.seconds ?? 0, d?.kpis.sessions ?? 0)}
			previous={q.compare ? avg(d?.previous.seconds ?? 0, d?.previous.sessions ?? 0) : null}
			color="#e0b45b"
			compareLabel={vs}
			loading={data.loading && !d}
		/>
		<KpiCard
			label={t('analytics.kpi.completion')}
			value={formatPercent((d?.kpis.completed ?? 0) / Math.max(1, d?.kpis.plays ?? 0))}
			current={(d?.kpis.completed ?? 0) / Math.max(1, d?.kpis.plays ?? 0)}
			previous={q.compare && d && d.previous.plays > 0
				? d.previous.completed / d.previous.plays
				: null}
			color="#6fbf73"
			compareLabel={vs}
			hint={t('analytics.kpi.completion_hint')}
			loading={data.loading && !d}
		/>
		<KpiCard
			label={t('analytics.kpi.online')}
			value={formatNumber(d?.online)}
			current={d?.online ?? 0}
			color="#6fbf73"
			loading={data.loading && !d}
		/>
	</div>

	<div class="grid gap-5 xl:grid-cols-3">
		<StatsCard
			class="xl:col-span-2"
			title={t('analytics.time_by_kind')}
			subtitle={t('analytics.time_by_kind_hint')}
			loading={data.loading && !d}
			error={data.error}
			onretry={data.retry}
			empty={!!d && d.kpis.sessions === 0}
			emptyText={t('analytics.empty_period')}
			exportable
		>
			<TimeChart
				labels={chart.labels}
				series={chart.series}
				format={formatDuration}
				axisFormat={formatHours}
				axisUnit={3600}
				title={t('analytics.time_by_kind')}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.active_users')}
			subtitle={t('analytics.active_users_hint')}
			loading={data.loading && !d}
			error={data.error}
			onretry={data.retry}
			skeleton="tiles"
		>
			<dl class="grid grid-cols-3 gap-3 text-center">
				{#each [['dau', d?.active.dau], ['wau', d?.active.wau], ['mau', d?.active.mau]] as [key, value] (key)}
					<div class="rounded-lg bg-white/5 p-3">
						<dt class="text-xs text-neutral-400" title={t(`analytics.${key}_hint`)}>
							{t(`analytics.${key}`)}
						</dt>
						<dd class="mt-1 text-2xl font-semibold tabular-nums">
							{formatNumber(value as number | undefined)}
						</dd>
					</div>
				{/each}
			</dl>
			<h3 class="mt-5 mb-2 text-sm font-medium text-neutral-300">{t('analytics.kinds_share')}</h3>
			<BarList
				label={t('analytics.kinds_share')}
				items={(d?.kinds ?? []).map((k) => ({
					key: k.key,
					label: kindLabel(k.key),
					value: k.seconds,
					display: formatDuration(k.seconds),
					color: kindColor(k.key),
					icon: KIND_ICONS[k.key]
				}))}
				onselect={onkind}
			/>
		</StatsCard>
	</div>

	<div class="grid gap-5 xl:grid-cols-2">
		<LiveNow {token} {onuser} />
		<StatsCard
			title={t('analytics.recent_sessions')}
			subtitle={t('analytics.recent_sessions_hint')}
			loading={recent.loading && !recent.data}
			error={recent.error}
			onretry={recent.retry}
			empty={recent.data?.length === 0}
			skeleton="list"
		>
			<SessionTable rows={recent.data ?? []} {token} {onuser} compact />
		</StatsCard>
	</div>
</div>
