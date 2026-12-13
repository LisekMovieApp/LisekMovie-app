<!--
  Faza 37 — Apps and devices: viewing per application (Web, Android,
  Android TV, Desktop, iOS) and over time, versions in use with the
  outdated ones marked against the server's policy, adoption of new
  versions, architectures and systems, and direct play vs transcoding per
  application (which app forces transcoding, and why). A click on an app
  filters the whole page by it.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import StatsCard from '../StatsCard.svelte';
	import BarList from '../BarList.svelte';
	import TimeChart from '../TimeChart.svelte';
	import { Loader } from '../loader.svelte';
	import { statsGet, type AppsResponse, type Point } from '../api';
	import { METHOD_COLORS, paletteColor } from '../colors';
	import { bucketLabel, formatDuration, formatNumber, formatPercent } from '../format';
	import { methodLabel, reasonLabel } from '../labels';
	import { buildSeries, keysBySize } from '../charts';
	import { appIcon, appLabel } from '$lib/devices/labels';
	import { methodShares } from '../appStats';

	let {
		token,
		query,
		onfilter
	}: { token: string; query: string; onfilter: (key: 'apps', value: string) => void } = $props();

	const data = new Loader<AppsResponse>((qs) => statsGet(token, 'apps', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	const d = $derived(data.data);
	const loading = $derived(data.loading && !d);

	const appItems = $derived(
		(d?.apps ?? []).map((r, i) => ({
			key: r.key,
			label: appLabel(r.key),
			icon: appIcon(r.key),
			value: r.seconds,
			display: `${formatDuration(r.seconds)} · ${t('analytics.sessions_n', { count: formatNumber(r.sessions) })}`,
			color: paletteColor(i)
		}))
	);
	const overTime = $derived.by(() => {
		if (!d) return { labels: [] as string[], series: [] };
		const keys = keysBySize(d.series);
		return {
			labels: d.range.buckets.map((b) => bucketLabel(b, d.range.granularity)),
			series: buildSeries(d.range.buckets, d.series, keys, appLabel, (_k, i) => paletteColor(i))
		};
	});
	const adoption = $derived.by(() => {
		if (!d) return { labels: [] as string[], series: [] };
		const points: Point[] = d.adoption.map((p) => ({
			bucket: p.bucket,
			key: `${p.app}|${p.version}`,
			seconds: 0,
			sessions: p.devices,
			users: p.devices
		}));
		const keys = keysBySize(points, (p) => p.sessions).slice(0, 8);
		const label = (k: string) => {
			const [app, version] = k.split('|');
			return `${appLabel(app)} ${version}`;
		};
		return {
			labels: d.range.buckets.map((b) => bucketLabel(b, d.range.granularity)),
			series: buildSeries(d.range.buckets, points, keys, label, (_k, i) => paletteColor(i), (p) => p.sessions)
		};
	});
	const devicesOf = (rows: { key: string; sessions: number }[]) =>
		rows.map((r, i) => ({
			key: r.key,
			label: r.key === 'unknown' ? t('analytics.unknown') : r.key,
			value: r.sessions,
			display: t('analytics_apps.devices_n', { count: formatNumber(r.sessions) }),
			color: paletteColor(i)
		}));
	const shares = $derived(methodShares(d?.methods ?? []));
	const statusClass: Record<string, string> = {
		ok: 'bg-emerald-500/15 text-emerald-300',
		update_recommended: 'bg-gold/15 text-gold',
		update_required: 'bg-red-500/15 text-red-300',
		unknown: 'bg-white/10 text-neutral-400'
	};
</script>

<div class="flex flex-col gap-5">
	<div class="stats-grid grid gap-5">
		<StatsCard
			title={t('analytics_apps.apps')}
			subtitle={t('analytics_apps.apps_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.apps.length === 0}
			skeleton="list"
		>
			<BarList label={t('analytics_apps.apps')} items={appItems} onselect={(k) => onfilter('apps', k)} />
		</StatsCard>
		<StatsCard
			title={t('analytics_apps.methods')}
			subtitle={t('analytics_apps.methods_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={shares.length === 0}
			skeleton="list"
		>
			<ul class="flex flex-col gap-3 text-sm">
				{#each shares as row (row.app)}
					<li>
						<p class="mb-1 flex items-center justify-between gap-2">
							<span class="inline-flex items-center gap-1.5"
								><Icon name={appIcon(row.app)} class="size-4 text-neutral-400" />{appLabel(row.app)}</span
							>
							<span class="text-xs text-neutral-400 tabular-nums"
								>{methodLabel('transcode')}: {formatPercent(row.transcode)}</span
							>
						</p>
						<div class="flex h-2.5 overflow-hidden rounded-full bg-white/5" role="img" aria-label={`${appLabel(row.app)}: ${formatPercent(row.direct_play)} ${methodLabel('direct_play')}, ${formatPercent(row.remux)} ${methodLabel('remux')}, ${formatPercent(row.transcode)} ${methodLabel('transcode')}`}>
							{#each ['direct_play', 'remux', 'transcode'] as const as m (m)}
								<span style:width={`${row[m] * 100}%`} style:background={METHOD_COLORS[m]}></span>
							{/each}
						</div>
					</li>
				{/each}
			</ul>
		</StatsCard>
	</div>

	<StatsCard
		title={t('analytics_apps.over_time')}
		{loading}
		error={data.error}
		onretry={data.retry}
		empty={!!d && d.series.length === 0}
		exportable
	>
		<TimeChart labels={overTime.labels} series={overTime.series} format={(v) => formatDuration(v)} title={t('analytics_apps.over_time')} />
	</StatsCard>

	<StatsCard
		title={t('analytics_apps.versions')}
		subtitle={t('analytics_apps.versions_hint')}
		{loading}
		error={data.error}
		onretry={data.retry}
		empty={d?.versions.length === 0}
		skeleton="list"
	>
		<div class="overflow-x-auto">
			<table class="w-full text-left text-sm whitespace-nowrap">
				<tbody>
					{#each d?.versions ?? [] as v (v.app + v.version)}
						<tr class="border-t border-white/5 first:border-t-0" data-testid="version-row">
							<td class="py-2 pr-3">
								<span class="inline-flex items-center gap-1.5"
									><Icon name={appIcon(v.app)} class="size-4 text-neutral-400" />{appLabel(v.app)}</span
								>
							</td>
							<td class="py-2 pr-3 font-mono">{v.version || t('analytics_apps.no_version')}</td>
							<td class="py-2 pr-3 text-neutral-300 tabular-nums">{t('analytics_apps.devices_n', { count: formatNumber(v.devices) })}</td>
							<td class="py-2 pr-3 text-neutral-300 tabular-nums">{t('analytics_apps.people_n', { count: formatNumber(v.users) })}</td>
							<td class="py-2">
								<span class="rounded-full px-2 py-0.5 text-xs {statusClass[v.status] ?? statusClass.unknown}"
									>{t(`analytics_apps.status.${v.status}`)}</span
								>
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	</StatsCard>

	<StatsCard
		title={t('analytics_apps.adoption')}
		subtitle={t('analytics_apps.adoption_hint')}
		{loading}
		error={data.error}
		onretry={data.retry}
		empty={!!d && d.adoption.length === 0}
		exportable
	>
		<TimeChart labels={adoption.labels} series={adoption.series} format={(v) => formatNumber(v)} title={t('analytics_apps.adoption')} />
	</StatsCard>

	<div class="stats-grid grid gap-5">
		<StatsCard
			title={t('analytics_apps.architectures')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.architectures.length === 0}
			skeleton="list"
		>
			<BarList label={t('analytics_apps.architectures')} items={devicesOf(d?.architectures ?? [])} />
		</StatsCard>
		<StatsCard
			title={t('analytics_apps.systems')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.systems.length === 0}
			skeleton="list"
		>
			<BarList label={t('analytics_apps.systems')} items={devicesOf(d?.systems ?? [])} />
		</StatsCard>
		<StatsCard
			title={t('analytics_apps.reasons')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.reasons.length === 0}
			emptyText={t('analytics.reasons_none')}
			skeleton="list"
		>
			<ul class="flex flex-col gap-1.5 text-sm">
				{#each d?.reasons ?? [] as r (r.app + r.reason)}
					<li class="flex items-center justify-between gap-3">
						<span class="inline-flex min-w-0 items-center gap-1.5 truncate"
							><Icon name={appIcon(r.app)} class="size-4 shrink-0 text-neutral-400" />{appLabel(r.app)} · {reasonLabel(r.reason)}</span
						>
						<span class="text-neutral-400 tabular-nums">{formatNumber(r.sessions)}</span>
					</li>
				{/each}
			</ul>
		</StatsCard>
	</div>
</div>
