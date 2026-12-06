<!--
  Faza 35 — an account's card: last activity, time and sessions in the
  period, days in a row (now and the longest), what kinds, libraries,
  genres and devices, when (weekday × hour), favourite titles and the
  last 50 sessions.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Modal from '$lib/components/Modal.svelte';
	import Avatar from '$lib/components/Avatar.svelte';
	import StatsCard from './StatsCard.svelte';
	import Heatmap from './Heatmap.svelte';
	import BarList from './BarList.svelte';
	import RankingList from './RankingList.svelte';
	import SessionTable from './SessionTable.svelte';
	import { Loader } from './loader.svelte';
	import { avatarUrl, fetchUser, type Ranked, type UserDetail } from './api';
	import { KIND_ICONS, kindColor, libraryLook, paletteColor } from './colors';
	import { formatDateTime, formatDuration, formatNumber } from './format';
	import { browserLabel, categoryOf, deviceLabel, kindLabel, platformLabel } from './labels';

	let {
		token,
		query,
		id,
		onclose,
		onitem
	}: {
		token: string;
		query: string;
		id: string;
		onclose: () => void;
		onitem: (category: string, row: Ranked) => void;
	} = $props();

	const data = new Loader<UserDetail>((qs) => fetchUser(token, qs, id));
	$effect(() => {
		void data.load(query);
	});
	const d = $derived(data.data);
	const loading = $derived(data.loading && !d);
	function device(key: string): string {
		const [platform, type, browser] = key.split('/');
		return [
			platformLabel(platform),
			deviceLabel(type),
			browser && browser !== 'unknown' ? browserLabel(browser) : ''
		]
			.filter(Boolean)
			.join(' · ');
	}
</script>

<Modal title={d?.username ?? t('analytics.user_card')} size="xl" {onclose}>
	<div class="flex flex-col gap-4">
		{#if d}
			<div class="flex flex-wrap items-center gap-4">
				<Avatar
					username={d.username}
					url={avatarUrl(d.user_id, d.avatar_version, token)}
					class="size-16 text-2xl"
				/>
				<dl class="grid flex-1 grid-cols-2 gap-3 text-sm sm:grid-cols-4">
					<div>
						<dt class="text-xs text-neutral-400">{t('analytics.kpi.time')}</dt>
						<dd class="font-semibold tabular-nums">{formatDuration(d.seconds)}</dd>
					</div>
					<div>
						<dt class="text-xs text-neutral-400">{t('analytics.kpi.sessions')}</dt>
						<dd class="font-semibold tabular-nums">{formatNumber(d.sessions)}</dd>
					</div>
					<div>
						<dt class="text-xs text-neutral-400">{t('analytics.streak')}</dt>
						<dd class="font-semibold tabular-nums">
							{t('analytics.streak_value', {
								current: d.current_streak,
								longest: d.longest_streak
							})}
						</dd>
					</div>
					<div>
						<dt class="text-xs text-neutral-400">{t('analytics.col.last_active')}</dt>
						<dd class="font-semibold">{formatDateTime(d.last_active)}</dd>
					</div>
				</dl>
			</div>
		{/if}
		<div class="grid gap-4 lg:grid-cols-3">
			<StatsCard
				title={t('analytics.kinds_share')}
				{loading}
				error={data.error}
				onretry={data.retry}
				empty={d?.kinds.length === 0}
				skeleton="list"
			>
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
				/>
			</StatsCard>
			<StatsCard
				title={t('analytics.favourite_libraries')}
				{loading}
				error={data.error}
				onretry={data.retry}
				empty={d?.libraries.length === 0}
				skeleton="list"
			>
				<BarList
					label={t('analytics.favourite_libraries')}
					items={(d?.libraries ?? []).map((l, i) => ({
						key: l.library_id ?? `tv-${i}`,
						label: l.name ?? t('analytics.own_tv'),
						value: l.seconds,
						display: formatDuration(l.seconds),
						color: libraryLook(l.library_type ?? '').color,
						icon: libraryLook(l.library_type ?? 'tv').icon
					}))}
				/>
			</StatsCard>
			<StatsCard
				title={t('analytics.favourite_genres')}
				{loading}
				error={data.error}
				onretry={data.retry}
				empty={d?.genres.length === 0}
				skeleton="list"
			>
				<BarList
					label={t('analytics.favourite_genres')}
					items={(d?.genres ?? []).map((g, i) => ({
						key: g.key,
						label: g.key,
						value: g.seconds,
						display: formatDuration(g.seconds),
						color: paletteColor(i)
					}))}
				/>
			</StatsCard>
		</div>
		<div class="grid gap-4 lg:grid-cols-3">
			<StatsCard
				class="lg:col-span-2"
				title={t('analytics.heatmap')}
				{loading}
				error={data.error}
				onretry={data.retry}
				empty={d?.heatmap.length === 0}
				exportable
			>
				<Heatmap cells={d?.heatmap ?? []} title={t('analytics.heatmap')} />
			</StatsCard>
			<StatsCard
				title={t('analytics.devices_title')}
				{loading}
				error={data.error}
				onretry={data.retry}
				empty={d?.devices.length === 0}
				skeleton="list"
			>
				<BarList
					label={t('analytics.devices_title')}
					items={(d?.devices ?? []).map((x, i) => ({
						key: x.key,
						label: device(x.key),
						value: x.seconds,
						display: formatDuration(x.seconds),
						color: paletteColor(i)
					}))}
				/>
			</StatsCard>
		</div>
		<StatsCard
			title={t('analytics.favourite_titles')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.top.length === 0}
			skeleton="list"
		>
			<RankingList
				rows={d?.top ?? []}
				label={t('analytics.favourite_titles')}
				onselect={(row) => onitem(categoryOf(row), row)}
			/>
		</StatsCard>
		<StatsCard
			title={t('analytics.history')}
			subtitle={t('analytics.history_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.history.length === 0}
			skeleton="list"
		>
			<SessionTable rows={d?.history ?? []} {token} />
		</StatsCard>
	</div>
</Modal>
