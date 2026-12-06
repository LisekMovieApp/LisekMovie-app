<!--
  Faza 35 — Live TV (own channels and IPTV): time watched and the most
  viewers at once, channels and programmes, own vs IPTV, viewers over
  time for the busiest channels, and how many viewers stayed after an ad
  block / ident (viewers in the minute after the block vs the minute
  before it).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import StatsCard from '../StatsCard.svelte';
	import KpiCard from '../KpiCard.svelte';
	import TimeChart from '../TimeChart.svelte';
	import BarList from '../BarList.svelte';
	import { Loader } from '../loader.svelte';
	import { statsGet, type TvResponse } from '../api';
	import { FAMILY_COLORS, paletteColor } from '../colors';
	import {
		bucketLabel,
		formatDateTime,
		formatDuration,
		formatHours,
		formatNumber,
		formatPercent
	} from '../format';
	import { buildSeries, keysBySize } from '../charts';
	import { kindLabel } from '../labels';

	let {
		token,
		query,
		onchannel
	}: { token: string; query: string; onchannel: (id: string, kind: string, name: string) => void } =
		$props();

	const data = new Loader<TvResponse>((qs) => statsGet(token, 'tv', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	const d = $derived(data.data);
	const s = $derived(d?.summary);
	const loading = $derived(data.loading && !d);
	const empty = $derived(!!s && s.minutes === 0);
	const charts = $derived.by(() => {
		if (!d) return { labels: [] as string[], time: [], peak: [] };
		const keys = keysBySize(d.series);
		const labels = d.range.buckets.map((b) => bucketLabel(b, d.range.granularity));
		return {
			labels,
			time: buildSeries(
				d.range.buckets,
				d.series,
				keys,
				(k) => k,
				(_, i) => paletteColor(i)
			),
			peak: buildSeries(
				d.range.buckets,
				d.series,
				keys,
				(k) => k,
				(_, i) => paletteColor(i),
				(p) => p.sessions
			)
		};
	});
</script>

<div class="flex flex-col gap-5">
	<div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
		<KpiCard
			label={t('analytics.tv.time')}
			value={formatDuration((s?.minutes ?? 0) * 60)}
			current={s?.minutes ?? 0}
			color={FAMILY_COLORS.tv}
			{loading}
		/>
		<KpiCard
			label={t('analytics.tv.viewers')}
			value={formatNumber(s?.viewers)}
			current={s?.viewers ?? 0}
			{loading}
		/>
		<KpiCard
			label={t('analytics.tv.peak')}
			value={formatNumber(s?.peak_viewers)}
			current={s?.peak_viewers ?? 0}
			hint={s?.peak_at ? formatDateTime(s.peak_at) : ''}
			{loading}
		/>
		<KpiCard
			label={t('analytics.tv.own_vs_iptv')}
			value={`${formatPercent((s?.own_minutes ?? 0) / Math.max(1, s?.minutes ?? 0))} / ${formatPercent((s?.iptv_minutes ?? 0) / Math.max(1, s?.minutes ?? 0))}`}
			current={0}
			{loading}
		/>
	</div>

	<div class="grid gap-5 xl:grid-cols-2">
		<StatsCard
			title={t('analytics.tv.time_by_channel')}
			{loading}
			error={data.error}
			onretry={data.retry}
			{empty}
			emptyText={t('analytics.tv.empty')}
			exportable
		>
			<TimeChart
				labels={charts.labels}
				series={charts.time}
				format={formatDuration}
				axisFormat={formatHours}
				axisUnit={3600}
				title={t('analytics.tv.time_by_channel')}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.tv.peak_by_channel')}
			subtitle={t('analytics.tv.peak_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			{empty}
			emptyText={t('analytics.tv.empty')}
			exportable
		>
			<TimeChart
				labels={charts.labels}
				series={charts.peak}
				mode="lines"
				format={(v) => formatNumber(v)}
				title={t('analytics.tv.peak_by_channel')}
			/>
		</StatsCard>
	</div>

	<div class="grid gap-5 lg:grid-cols-2 2xl:grid-cols-3">
		<StatsCard
			title={t('analytics.tv.channels')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={s?.channels.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.tv.channels')}
				items={(s?.channels ?? []).map((c, i) => ({
					key: c.channel_id,
					label: c.name ?? t('analytics.deleted_title'),
					value: c.minutes,
					display: formatDuration(c.minutes * 60),
					sub: t('analytics.tv.channel_sub', {
						kind: kindLabel(c.kind),
						viewers: c.viewers,
						peak: c.peak_viewers
					}),
					color: paletteColor(i)
				}))}
				onselect={(id) => {
					const c = s?.channels.find((x) => x.channel_id === id);
					if (c) onchannel(c.channel_id, c.kind, c.name ?? '');
				}}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.tv.programmes')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={s?.programmes.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.tv.programmes')}
				items={(s?.programmes ?? []).map((p) => ({
					key: `${p.channel_id}-${p.programme}`,
					label: p.programme,
					value: p.minutes,
					display: formatDuration(p.minutes * 60),
					sub: t('analytics.tv.programme_sub', { channel: p.channel ?? '', viewers: p.viewers })
				}))}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.tv.breaks')}
			subtitle={t('analytics.tv.breaks_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={s?.breaks.length === 0}
			emptyText={t('analytics.tv.breaks_none')}
			skeleton="list"
		>
			<BarList
				label={t('analytics.tv.breaks')}
				share={false}
				items={(s?.breaks ?? []).map((b) => ({
					key: b.channel_id,
					label: b.name ?? t('analytics.deleted_title'),
					value: b.viewers_after / Math.max(1, b.viewers_before),
					display: formatPercent(b.viewers_after / Math.max(1, b.viewers_before)),
					sub: t('analytics.tv.break_sub', {
						blocks: b.blocks,
						before: b.viewers_before,
						after: b.viewers_after
					}),
					color: '#e0b45b'
				}))}
			/>
		</StatsCard>
	</div>
</div>
