<!--
  Faza 35 — Devices and playback: systems, device types, browsers and
  apps; direct play vs remux vs transcoding over time (a rising share of
  transcoding says the hardware or the formats need a look), why it
  transcodes, source resolutions, codecs and bitrate. A click on a slice
  filters the whole page by it. Below: playback quality of the newest
  sessions (Faza 4).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import type { components } from '$lib/api/schema';
	import { api } from '$lib/playback/api';
	import { formatTime } from '$lib/player/format';
	import StatsCard from '../StatsCard.svelte';
	import BarList from '../BarList.svelte';
	import TimeChart from '../TimeChart.svelte';
	import { Loader } from '../loader.svelte';
	import { statsGet, type Breakdown, type DevicesResponse } from '../api';
	import { METHOD_COLORS, paletteColor } from '../colors';
	import {
		bucketLabel,
		formatDateTime,
		formatDuration,
		formatNumber,
		formatPercent
	} from '../format';
	import { browserLabel, deviceLabel, methodLabel, platformLabel, reasonLabel } from '../labels';
	import { buildSeries } from '../charts';

	type SessionQuality = components['schemas']['SessionQuality'];

	let {
		token,
		query,
		onfilter
	}: {
		token: string;
		query: string;
		onfilter: (key: 'platforms' | 'devices' | 'browsers' | 'methods', value: string) => void;
	} = $props();

	const data = new Loader<DevicesResponse>((qs) => statsGet(token, 'devices', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	const d = $derived(data.data);
	const loading = $derived(data.loading && !d);

	const share = (
		rows: Breakdown[],
		label: (k: string) => string,
		colorOf?: (k: string, i: number) => string,
		by: 'seconds' | 'sessions' = 'seconds'
	) =>
		rows.map((r, i) => ({
			key: r.key,
			label: label(r.key),
			value: by === 'seconds' ? r.seconds : r.sessions,
			display:
				by === 'seconds'
					? formatDuration(r.seconds)
					: t('analytics.sessions_n', { count: formatNumber(r.sessions) }),
			color: colorOf ? colorOf(r.key, i) : paletteColor(i)
		}));
	const methods = $derived.by(() => {
		if (!d) return { labels: [] as string[], series: [] };
		const keys = ['direct_play', 'remux', 'transcode'].filter((k) =>
			d.methods_over_time.some((p) => p.key === k)
		);
		return {
			labels: d.range.buckets.map((b) => bucketLabel(b, d.range.granularity)),
			series: buildSeries(
				d.range.buckets,
				d.methods_over_time,
				keys,
				methodLabel,
				(k) => METHOD_COLORS[k] ?? '#888',
				(p) => p.sessions
			)
		};
	});
	const transcodeShare = $derived(
		d && d.quality.sessions > 0 ? d.quality.transcoded / d.quality.sessions : 0
	);

	// Faza 4: playback quality of the newest sessions.
	let quality = $state<SessionQuality[]>([]);
	let qualityFailed = $state(false);
	async function loadQuality() {
		try {
			quality = await api<SessionQuality[]>(token, '/api/admin/stats/playback?limit=30');
			qualityFailed = false;
		} catch {
			qualityFailed = true;
		}
	}
	onMount(() => {
		void loadQuality();
		const timer = setInterval(loadQuality, 15000);
		return () => clearInterval(timer);
	});
</script>

<div class="flex flex-col gap-5">
	<div class="stats-grid grid gap-5">
		<StatsCard
			title={t('analytics.platforms')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.platforms.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.platforms')}
				items={share(d?.platforms ?? [], platformLabel)}
				onselect={(k) => onfilter('platforms', k)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.device_types')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.device_types.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.device_types')}
				items={share(d?.device_types ?? [], deviceLabel)}
				onselect={(k) => onfilter('devices', k)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.browsers_title')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.browsers.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.browsers_title')}
				items={share(d?.browsers ?? [], browserLabel)}
				onselect={(k) => onfilter('browsers', k)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.methods')}
			subtitle={t('analytics.methods_hint', { pct: formatPercent(transcodeShare) })}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.methods.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.methods')}
				items={share(d?.methods ?? [], methodLabel, (k) => METHOD_COLORS[k] ?? '#888', 'sessions')}
				onselect={(k) => onfilter('methods', k)}
			/>
		</StatsCard>
	</div>

	<StatsCard
		title={t('analytics.methods_over_time')}
		subtitle={t('analytics.methods_over_time_hint')}
		{loading}
		error={data.error}
		onretry={data.retry}
		empty={!!d && d.methods_over_time.length === 0}
		exportable
	>
		<TimeChart
			labels={methods.labels}
			series={methods.series}
			format={(v) => formatNumber(v)}
			title={t('analytics.methods_over_time')}
		/>
	</StatsCard>

	<div class="stats-grid grid gap-5">
		<StatsCard
			title={t('analytics.reasons_title')}
			subtitle={t('analytics.reasons_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.reasons.length === 0}
			emptyText={t('analytics.reasons_none')}
			skeleton="list"
		>
			<BarList
				label={t('analytics.reasons_title')}
				items={share(d?.reasons ?? [], reasonLabel, undefined, 'sessions')}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.resolutions')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.resolutions.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.resolutions')}
				items={share(
					d?.resolutions ?? [],
					(k) => (k === 'unknown' ? t('analytics.unknown') : k.toUpperCase()),
					undefined,
					'sessions'
				)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.video_codecs')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.video_codecs.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.video_codecs')}
				items={share(
					d?.video_codecs ?? [],
					(k) => (k === 'unknown' ? t('analytics.unknown') : k),
					undefined,
					'sessions'
				)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.audio_codecs')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.audio_codecs.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.audio_codecs')}
				items={share(
					d?.audio_codecs ?? [],
					(k) => (k === 'unknown' ? t('analytics.unknown') : k),
					undefined,
					'sessions'
				)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.clients')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.clients.length === 0}
			skeleton="list"
		>
			<BarList
				label={t('analytics.clients')}
				items={share(
					d?.clients ?? [],
					(k) => (k === 'unknown' ? t('analytics.unknown') : k),
					undefined,
					'sessions'
				)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.quality')}
			{loading}
			error={data.error}
			onretry={data.retry}
			skeleton="tiles"
		>
			<dl class="grid grid-cols-2 gap-3 text-sm">
				<div class="rounded-lg bg-white/5 p-3">
					<dt class="text-xs text-neutral-400">{t('analytics.avg_bitrate')}</dt>
					<dd class="mt-1 text-lg font-semibold tabular-nums">
						{d?.quality.avg_bitrate_kbps
							? t('player.mbps', { value: (d.quality.avg_bitrate_kbps / 1000).toFixed(1) })
							: t('analytics.unknown')}
					</dd>
				</div>
				<div class="rounded-lg bg-white/5 p-3">
					<dt class="text-xs text-neutral-400">{t('analytics.transcode_share')}</dt>
					<dd class="mt-1 text-lg font-semibold tabular-nums">{formatPercent(transcodeShare)}</dd>
				</div>
				<div class="rounded-lg bg-white/5 p-3">
					<dt class="text-xs text-neutral-400">{t('analytics.video_sessions')}</dt>
					<dd class="mt-1 text-lg font-semibold tabular-nums">
						{formatNumber(d?.quality.sessions)}
					</dd>
				</div>
				<div class="rounded-lg bg-white/5 p-3">
					<dt class="text-xs text-neutral-400">{t('analytics.stalls')}</dt>
					<dd class="mt-1 text-lg font-semibold tabular-nums">{formatNumber(d?.quality.stalls)}</dd>
				</div>
			</dl>
		</StatsCard>
	</div>

	<StatsCard
		title={t('player.quality_title')}
		subtitle={t('player.quality_hint')}
		error={qualityFailed ? 'player.load_failed' : null}
		onretry={loadQuality}
		empty={!qualityFailed && quality.length === 0}
		emptyText={t('player.list_empty')}
	>
		<div class="overflow-x-auto">
			<table class="w-full text-left text-sm whitespace-nowrap">
				<thead class="text-xs text-neutral-400">
					<tr>
						<th class="py-2 pr-3 font-normal">{t('player.quality_started')}</th>
						<th class="py-2 pr-3 font-normal">{t('player.user')}</th>
						<th class="py-2 pr-3 font-normal">{t('player.quality_item')}</th>
						<th class="py-2 pr-3 font-normal">{t('player.diag_mode')}</th>
						<th class="py-2 pr-3 font-normal">{t('player.quality_client')}</th>
						<th class="py-2 pr-3 text-right font-normal">{t('player.quality_position')}</th>
						<th class="py-2 pr-3 text-right font-normal">{t('player.quality_stalls')}</th>
						<th class="py-2 text-right font-normal">{t('player.diag_bandwidth')}</th>
					</tr>
				</thead>
				<tbody>
					{#each quality as row (row.id)}
						<tr class="border-t border-white/5">
							<td class="py-2 pr-3"
								><span
									class="mr-1.5 inline-block size-2 rounded-full {row.active
										? 'bg-emerald-400'
										: 'bg-neutral-600'}"
									title={row.active ? t('player.quality_active') : t('player.quality_ended')}
								></span>{formatDateTime(row.started_at)}</td
							>
							<td class="py-2 pr-3">{row.username}</td>
							<td class="max-w-56 truncate py-2 pr-3">{row.title}</td>
							<td class="py-2 pr-3">{methodLabel(row.play_method)}</td>
							<td class="max-w-48 truncate py-2 pr-3 text-neutral-300"
								>{[row.client_name, row.device_name].filter(Boolean).join(' · ')}</td
							>
							<td class="py-2 pr-3 text-right tabular-nums">{formatTime(row.position_seconds)}</td>
							<td class="py-2 pr-3 text-right tabular-nums {row.stall_count > 3 ? 'text-gold' : ''}"
								>{row.stall_count} / {t('player.seconds', {
									value: row.stall_seconds.toFixed(1)
								})}</td
							>
							<td class="py-2 text-right tabular-nums"
								>{row.bandwidth_kbps
									? t('player.mbps', { value: (row.bandwidth_kbps / 1000).toFixed(1) })
									: '–'}</td
							>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	</StatsCard>
</div>
