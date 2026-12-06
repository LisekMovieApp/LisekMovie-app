<!--
  Faza 35 — When: the weekday × hour heat map (for the current filters),
  the day profile (hours) and the week profile (weekdays), and the
  busiest days of the period.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import StatsCard from '../StatsCard.svelte';
	import Heatmap from '../Heatmap.svelte';
	import TimeChart from '../TimeChart.svelte';
	import BarList from '../BarList.svelte';
	import { Loader } from '../loader.svelte';
	import { statsGet, type OverviewResponse } from '../api';
	import { formatDate, formatDuration, formatHours } from '../format';

	let { token, query }: { token: string; query: string } = $props();

	const data = new Loader<OverviewResponse>((qs) => statsGet(token, 'overview', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	const d = $derived(data.data);
	const loading = $derived(data.loading && !d);
	const empty = $derived(!!d && d.kpis.sessions === 0);

	const hours = $derived.by(() => {
		const values = Array.from({ length: 24 }, () => 0);
		for (const c of d?.heatmap ?? []) values[c.hour] += c.seconds;
		return {
			labels: values.map((_, h) => `${h}`),
			series: [{ key: 'h', label: t('analytics.time'), color: '#bda24d', values }]
		};
	});
	const weekdays = $derived.by(() => {
		const values = Array.from({ length: 7 }, () => 0);
		for (const c of d?.heatmap ?? []) values[c.weekday - 1] += c.seconds;
		return {
			labels: values.map((_, i) => t(`analytics.weekdays_short.${i + 1}`)),
			series: [{ key: 'w', label: t('analytics.time'), color: '#4fb3a9', values }]
		};
	});
	const busiest = $derived(
		(d?.days ?? [])
			.filter((x) => x.seconds > 0)
			.toSorted((a, b) => b.seconds - a.seconds)
			.slice(0, 7)
	);
</script>

<div class="flex flex-col gap-5">
	<StatsCard
		title={t('analytics.heatmap')}
		subtitle={t('analytics.heatmap_hint', { tz: d?.range.timezone ?? '' })}
		{loading}
		error={data.error}
		onretry={data.retry}
		{empty}
		emptyText={t('analytics.empty_period')}
		exportable
	>
		<Heatmap cells={d?.heatmap ?? []} title={t('analytics.heatmap')} />
	</StatsCard>
	<div class="grid gap-5 lg:grid-cols-2 2xl:grid-cols-3">
		<StatsCard
			title={t('analytics.day_profile')}
			subtitle={t('analytics.day_profile_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			{empty}
			exportable
		>
			<TimeChart
				labels={hours.labels}
				series={hours.series}
				format={formatDuration}
				axisFormat={formatHours}
				axisUnit={3600}
				title={t('analytics.day_profile')}
				height={200}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.week_profile')}
			{loading}
			error={data.error}
			onretry={data.retry}
			{empty}
			exportable
		>
			<TimeChart
				labels={weekdays.labels}
				series={weekdays.series}
				format={formatDuration}
				axisFormat={formatHours}
				axisUnit={3600}
				title={t('analytics.week_profile')}
				height={200}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.busiest_days')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={busiest.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.busiest_days')}
				items={busiest.map((x) => ({
					key: x.day,
					label: formatDate(x.day),
					value: x.seconds,
					display: formatDuration(x.seconds),
					sub: t('analytics.sessions_users', { sessions: x.sessions, users: x.users })
				}))}
			/>
		</StatsCard>
	</div>
</div>
