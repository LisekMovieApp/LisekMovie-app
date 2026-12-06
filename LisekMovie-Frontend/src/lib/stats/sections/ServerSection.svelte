<!--
  Faza 35 — Server resources: CPU and memory, FFmpeg processes and the
  outgoing bandwidth over time (one sample a minute, averaged to fit the
  range; kept 90 days), and the disk of the configuration folder.
  Samples come from /proc, so on other systems this stays empty.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import StatsCard from '../StatsCard.svelte';
	import KpiCard from '../KpiCard.svelte';
	import TimeChart from '../TimeChart.svelte';
	import { Loader } from '../loader.svelte';
	import { statsGet, type ServerResponse } from '../api';
	import { formatBytes, formatNumber, formatPercent } from '../format';

	let { token, query }: { token: string; query: string } = $props();

	const data = new Loader<ServerResponse>((qs) => statsGet(token, 'server', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	const d = $derived(data.data);
	const loading = $derived(data.loading && !d);
	const empty = $derived(!!d && d.samples.length === 0);
	const latest = $derived(d?.latest);
	const time = new Intl.DateTimeFormat(undefined, {
		day: 'numeric',
		month: 'numeric',
		hour: '2-digit',
		minute: '2-digit'
	});
	const labels = $derived((d?.samples ?? []).map((s) => time.format(new Date(s.at))));
	const cpu = $derived([
		{
			key: 'cpu',
			label: t('analytics.server.cpu'),
			color: '#bda24d',
			values: (d?.samples ?? []).map((s) => s.cpu_percent ?? 0)
		},
		{
			key: 'mem',
			label: t('analytics.server.memory'),
			color: '#4fb3a9',
			values: (d?.samples ?? []).map((s) =>
				s.mem_total_bytes ? ((s.mem_used_bytes ?? 0) / s.mem_total_bytes) * 100 : 0
			)
		}
	]);
	const ffmpeg = $derived([
		{
			key: 'ffmpeg',
			label: t('analytics.server.ffmpeg'),
			color: '#e0715b',
			values: (d?.samples ?? []).map((s) => s.ffmpeg_processes ?? 0)
		}
	]);
	const net = $derived([
		{
			key: 'tx',
			label: t('analytics.server.tx'),
			color: '#5b9be0',
			values: (d?.samples ?? []).map((s) => s.tx_bytes_per_second ?? 0)
		},
		{
			key: 'rx',
			label: t('analytics.server.rx'),
			color: '#b07cd8',
			values: (d?.samples ?? []).map((s) => s.rx_bytes_per_second ?? 0)
		}
	]);
	const rate = (v: number) => `${formatBytes(v)}/s`;
</script>

<div class="flex flex-col gap-5">
	<div class="grid grid-cols-2 gap-3 lg:grid-cols-5">
		<KpiCard
			label={t('analytics.server.cpu_now')}
			value={latest?.cpu_percent != null ? formatPercent(latest.cpu_percent / 100) : '–'}
			current={0}
			{loading}
		/>
		<KpiCard
			label={t('analytics.server.memory_now')}
			value={latest?.mem_used_bytes != null
				? `${formatBytes(latest.mem_used_bytes)} / ${formatBytes(latest.mem_total_bytes)}`
				: '–'}
			current={0}
			{loading}
		/>
		<KpiCard
			label={t('analytics.server.disk')}
			value={latest?.disk_used_bytes != null
				? `${formatBytes(latest.disk_used_bytes)} / ${formatBytes(latest.disk_total_bytes)}`
				: '–'}
			current={0}
			hint={t('analytics.server.disk_hint')}
			{loading}
		/>
		<KpiCard
			label={t('analytics.server.ffmpeg_now')}
			value={formatNumber(latest?.ffmpeg_processes)}
			current={0}
			{loading}
		/>
		<KpiCard
			label={t('analytics.server.transcodes_now')}
			value={formatNumber(d?.transcodes)}
			current={0}
			{loading}
		/>
	</div>
	<div class="grid gap-5 xl:grid-cols-2">
		<StatsCard
			title={t('analytics.server.cpu_memory')}
			subtitle={t('analytics.server.hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			{empty}
			emptyText={t('analytics.server.empty')}
			exportable
		>
			<TimeChart
				{labels}
				series={cpu}
				mode="lines"
				format={(v) => formatPercent(v / 100)}
				title={t('analytics.server.cpu_memory')}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.server.ffmpeg')}
			{loading}
			error={data.error}
			onretry={data.retry}
			{empty}
			emptyText={t('analytics.server.empty')}
			exportable
		>
			<TimeChart
				{labels}
				series={ffmpeg}
				mode="lines"
				format={(v) => formatNumber(v)}
				title={t('analytics.server.ffmpeg')}
			/>
		</StatsCard>
		<StatsCard
			class="xl:col-span-2"
			title={t('analytics.server.network')}
			{loading}
			error={data.error}
			onretry={data.retry}
			{empty}
			emptyText={t('analytics.server.empty')}
			exportable
		>
			<TimeChart
				{labels}
				series={net}
				mode="lines"
				format={rate}
				title={t('analytics.server.network')}
			/>
		</StatsCard>
	</div>
</div>
