<!--
  Faza 35 — a title's details (from a ranking): activity per day, who
  watched / listened / read and how long, the sessions with where each
  one stopped, and where people give up (abandoned sessions per tenth).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Modal from '$lib/components/Modal.svelte';
	import Avatar from '$lib/components/Avatar.svelte';
	import StatsCard from './StatsCard.svelte';
	import TimeChart from './TimeChart.svelte';
	import SessionTable from './SessionTable.svelte';
	import { Loader } from './loader.svelte';
	import { avatarUrl, fetchItem, imageUrl, type ItemDetail } from './api';
	import { formatDate, formatDateTime, formatDuration, formatHours, formatNumber } from './format';
	import { categoryLabel } from './labels';

	let {
		token,
		query,
		category,
		id,
		title,
		onclose,
		onuser
	}: {
		token: string;
		query: string;
		category: string;
		id: string;
		title: string;
		onclose: () => void;
		onuser: (id: string) => void;
	} = $props();

	const data = new Loader<ItemDetail>((qs) => fetchItem(token, qs, category, id));
	$effect(() => {
		void data.load(query);
	});
	const d = $derived(data.data);
	const days = $derived({
		labels: (d?.days ?? []).map((x) => formatDate(x.day)),
		series: [
			{
				key: 'time',
				label: t('analytics.time'),
				color: '#bda24d',
				values: (d?.days ?? []).map((x) => x.seconds)
			}
		]
	});
	const dropoff = $derived({
		labels: (d?.dropoff ?? []).map((_, i) => `${i * 10}%`),
		series: [
			{ key: 'drop', label: t('analytics.abandoned'), color: '#e0b45b', values: d?.dropoff ?? [] }
		]
	});
	const cover = $derived(imageUrl(d?.image, token));
</script>

<Modal title={d?.title ?? title} size="xl" {onclose}>
	<div class="flex flex-col gap-4">
		<div class="flex items-center gap-4">
			{#if cover}<img
					src={cover}
					alt=""
					class="h-24 w-16 shrink-0 rounded object-cover ring-1 ring-white/10"
				/>{/if}
			<div class="min-w-0">
				<p class="text-xs text-neutral-400">{categoryLabel(category)}</p>
				{#if d?.subtitle}<p class="truncate text-sm text-neutral-300">{d.subtitle}</p>{/if}
				{#if d}
					<p class="mt-1 text-sm text-neutral-300">
						{t('analytics.item_summary', {
							time: formatDuration(d.days.reduce((a, b) => a + b.seconds, 0)),
							sessions: formatNumber(d.days.reduce((a, b) => a + b.sessions, 0)),
							viewers: formatNumber(d.viewers.length)
						})}
					</p>
				{/if}
			</div>
		</div>
		<StatsCard
			title={t('analytics.per_day')}
			loading={data.loading && !d}
			error={data.error}
			onretry={data.retry}
			empty={d?.days.length === 0}
			exportable
		>
			<TimeChart
				labels={days.labels}
				series={days.series}
				format={formatDuration}
				axisFormat={formatHours}
				axisUnit={3600}
				title={t('analytics.per_day')}
				height={180}
			/>
		</StatsCard>
		<div class="grid gap-4 lg:grid-cols-2">
			<StatsCard
				title={t('analytics.viewers')}
				loading={data.loading && !d}
				error={data.error}
				onretry={data.retry}
				empty={d?.viewers.length === 0}
				skeleton="list"
			>
				<ul class="flex flex-col gap-2">
					{#each d?.viewers ?? [] as v (v.user_id)}
						<li>
							<button
								type="button"
								class="flex w-full items-center gap-2.5 text-left hover:text-gold focus-visible:outline-2 focus-visible:outline-gold"
								onclick={() => onuser(v.user_id)}
							>
								<Avatar
									username={v.username}
									url={avatarUrl(v.user_id, v.avatar_version, token)}
									class="size-8 text-sm"
								/>
								<span class="min-w-0 flex-1">
									<span class="block truncate text-sm">{v.username}</span>
									<span class="block truncate text-xs text-neutral-500"
										>{t('analytics.viewer_sub', {
											sessions: v.sessions,
											completed: v.completed,
											last: formatDateTime(v.last_at)
										})}</span
									>
								</span>
								<span class="shrink-0 text-sm tabular-nums">{formatDuration(v.seconds)}</span>
							</button>
						</li>
					{/each}
				</ul>
			</StatsCard>
			<StatsCard
				title={t('analytics.dropoff')}
				subtitle={t('analytics.dropoff_hint')}
				loading={data.loading && !d}
				error={data.error}
				onretry={data.retry}
				empty={(d?.dropoff ?? []).every((x) => x === 0)}
				emptyText={t('analytics.dropoff_none')}
				exportable
			>
				<TimeChart
					labels={dropoff.labels}
					series={dropoff.series}
					format={(v) => formatNumber(v)}
					title={t('analytics.dropoff')}
					height={180}
				/>
			</StatsCard>
		</div>
		<StatsCard
			title={t('analytics.sessions')}
			loading={data.loading && !d}
			error={data.error}
			onretry={data.retry}
			empty={d?.sessions.length === 0}
			skeleton="list"
		>
			<SessionTable rows={d?.sessions ?? []} {token} {onuser} />
		</StatsCard>
	</div>
</Modal>
