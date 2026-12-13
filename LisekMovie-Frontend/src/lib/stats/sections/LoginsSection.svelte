<!--
  Faza 37 — the sign-in log: successful and failed sign-ins day by day
  (a jump in failures from many addresses is what guessing passwords
  looks like), then the rows with the app, device, method and place.
  Filters: the page's range, accounts and apps, plus the result here.
  CSV download of the same rows.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import StatsCard from '../StatsCard.svelte';
	import TimeChart from '../TimeChart.svelte';
	import { formatDate, formatNumber } from '../format';
	import { saveBlob } from '../api';
	import type { StatsQuery } from '../query';
	import LoginHistory from '$lib/devices/LoginHistory.svelte';
	import { logins, loginsCsv, rangeBounds, type LoginEntry, type LoginDay, type LoginQuery } from '$lib/devices/api';

	let { token, q }: { token: string; q: StatsQuery } = $props();

	let result = $state<'' | 'success' | 'failure'>('');
	let rows = $state<LoginEntry[]>([]);
	let days = $state<LoginDay[]>([]);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let more = $state(false);

	const PAGE = 100;
	const filter = $derived<LoginQuery>({
		...rangeBounds(q.range, q.from, q.to),
		users: q.users,
		apps: q.apps,
		result
	});

	async function load(before?: number) {
		loading = true;
		try {
			const data = await logins(token, { ...filter, limit: PAGE, before });
			rows = before ? [...rows, ...data.logins] : data.logins;
			if (!before) days = data.days;
			more = data.logins.length === PAGE;
			error = null;
		} catch {
			error = 'analytics.load_failed';
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		void filter;
		if (token) void load();
	});

	const chart = $derived({
		labels: days.map((d) => formatDate(d.day)),
		series: [
			{ key: 'failed', label: t('analytics_apps.failed_series'), color: '#f87171', values: days.map((d) => d.failed) },
			{ key: 'ok', label: t('analytics_apps.ok_series'), color: '#34d399', values: days.map((d) => d.succeeded) },
			{
				key: 'addresses',
				label: t('analytics_apps.addresses_series'),
				color: '#d5ad42',
				values: days.map((d) => d.failing_addresses)
			}
		]
	});

	async function csv() {
		try {
			saveBlob(await loginsCsv(token, filter), `lisek-logowania-${new Date().toISOString().slice(0, 10)}.csv`);
		} catch {
			error = 'analytics.load_failed';
		}
	}
</script>

<div class="flex flex-col gap-5">
	<StatsCard
		title={t('analytics_apps.failed_chart')}
		subtitle={t('analytics_apps.logins_hint')}
		loading={loading && days.length === 0}
		{error}
		onretry={() => load()}
		empty={!loading && days.length === 0}
		exportable
	>
		<TimeChart labels={chart.labels} series={chart.series} mode="lines" format={(v) => formatNumber(v)} title={t('analytics_apps.failed_chart')} />
	</StatsCard>

	<StatsCard
		title={t('analytics_apps.logins')}
		loading={loading && rows.length === 0}
		{error}
		onretry={() => load()}
		skeleton="list"
	>
		<div class="mb-3 flex flex-wrap items-center gap-2">
			{#each [['', 'result_all'], ['success', 'result_success'], ['failure', 'result_failure']] as const as [value, key] (value)}
				<button
					type="button"
					class="rounded-full border px-3 py-1 text-sm {result === value
						? 'border-gold bg-gold/15 text-gold'
						: 'border-white/15 text-neutral-300 hover:border-gold/60'}"
					aria-pressed={result === value}
					onclick={() => (result = value)}>{t(`analytics_apps.${key}`)}</button
				>
			{/each}
			<button type="button" class="ml-auto inline-flex items-center gap-1.5 rounded-lg border border-white/15 px-3 py-1 text-sm" onclick={csv}>
				<Icon name="download" class="size-4" />{t('analytics_apps.csv')}
			</button>
		</div>
		<LoginHistory logins={rows} showUser />
		{#if more}
			<button
				type="button"
				class="mt-3 rounded-lg border border-white/15 px-3 py-1.5 text-sm"
				disabled={loading}
				onclick={() => load(rows.at(-1)?.id)}>{t('analytics_apps.more')}</button
			>
		{/if}
	</StatsCard>
</div>
