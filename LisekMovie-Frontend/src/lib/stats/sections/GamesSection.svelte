<!--
  Faza 38 — the "Gry" section: games started per day, players and time
  played, each game and level, the most active players, and Lisie Oko's
  accuracy per level, the hardest titles and the most common mistakes.
  The range and users come from the shared filter bar.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import type { components } from '$lib/api/schema';
	import StatsCard from '../StatsCard.svelte';
	import KpiCard from '../KpiCard.svelte';
	import TimeChart from '../TimeChart.svelte';
	import BarList from '../BarList.svelte';
	import { Loader } from '../loader.svelte';
	import { statsGet } from '../api';
	import { paletteColor } from '../colors';
	import { formatDuration, formatNumber, formatPercent } from '../format';
	import { levelLabel } from '$lib/games/ui/labels';

	type GamesStats = components['schemas']['GamesStatsResponse'];

	let { token, query, onuser }: { token: string; query: string; onuser: (id: string) => void } =
		$props();

	const data = new Loader<GamesStats>((qs) => statsGet(token, 'games', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	const d = $derived(data.data);
	const loading = $derived(data.loading && !d);
	const gameName = (key: string) => t(`games.names.${key.replace('-', '_')}`);

	const totals = $derived.by(() => {
		const days = d?.days ?? [];
		const eye = d?.eye_accuracy ?? [];
		const rounds = eye.reduce((a, r) => a + r.rounds, 0);
		const correct = eye.reduce((a, r) => a + r.correct, 0);
		return {
			runs: days.reduce((a, p) => a + p.runs, 0),
			seconds: days.reduce((a, p) => a + p.seconds, 0),
			players: (d?.players ?? []).length,
			accuracy: rounds ? correct / rounds : null
		};
	});
	const empty = $derived(!!d && totals.runs === 0);

	const chart = $derived.by(() => {
		const days = d?.days ?? [];
		return {
			labels: days.map((p) =>
				new Date(`${p.day}T12:00:00`).toLocaleDateString('pl-PL', {
					day: 'numeric',
					month: 'short'
				})
			),
			series: [
				{
					key: 'runs',
					label: t('analytics.game_stats.runs'),
					color: paletteColor(0),
					values: days.map((p) => p.runs)
				},
				{
					key: 'players',
					label: t('analytics.game_stats.players'),
					color: paletteColor(1),
					values: days.map((p) => p.players)
				}
			]
		};
	});

	const byGame = $derived.by(() => {
		const sums: Record<string, { runs: number; seconds: number; players: number }> = {};
		for (const g of d?.games ?? []) {
			const s = (sums[g.game_key] ??= { runs: 0, seconds: 0, players: 0 });
			s.runs += g.runs;
			s.seconds += g.seconds;
			s.players = Math.max(s.players, g.players);
		}
		return Object.entries(sums).map(([key, s], i) => ({
			key,
			label: gameName(key),
			value: s.runs,
			display: formatNumber(s.runs),
			sub: t('analytics.game_stats.game_sub', {
				time: formatDuration(s.seconds),
				players: s.players
			}),
			color: paletteColor(i)
		}));
	});

	const byLevel = $derived(
		(d?.games ?? []).map((g) => ({
			key: `${g.game_key}:${g.difficulty}`,
			label: `${gameName(g.game_key)} · ${levelLabel(g.game_key, g.difficulty)}`,
			value: g.runs,
			display: formatNumber(g.runs)
		}))
	);

	const players = $derived(
		(d?.players ?? []).map((p) => ({
			key: p.user_id,
			label: p.username,
			value: p.seconds,
			display: formatDuration(p.seconds),
			sub: t('analytics.game_stats.player_sub', { runs: p.runs, achievements: p.achievements })
		}))
	);

	const hardest = $derived(
		(d?.hardest ?? []).map((h, i) => ({
			key: `${h.item_id ?? h.title}:${i}`,
			label: h.title,
			value: h.rounds ? h.correct / h.rounds : 0,
			display: formatPercent(h.rounds ? h.correct / h.rounds : 0),
			sub: t('analytics.game_stats.rounds', { count: h.rounds })
		}))
	);
</script>

<div class="flex flex-col gap-5">
	<div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
		<KpiCard
			label={t('analytics.game_stats.runs')}
			value={formatNumber(totals.runs)}
			current={totals.runs}
			{loading}
			spark={(d?.days ?? []).map((p) => p.runs)}
		/>
		<KpiCard
			label={t('analytics.game_stats.players')}
			value={formatNumber(totals.players)}
			current={totals.players}
			{loading}
		/>
		<KpiCard
			label={t('analytics.game_stats.time')}
			value={formatDuration(totals.seconds)}
			current={totals.seconds}
			{loading}
		/>
		<KpiCard
			label={t('analytics.game_stats.eye_accuracy')}
			value={totals.accuracy === null ? '–' : formatPercent(totals.accuracy)}
			current={totals.accuracy ?? 0}
			{loading}
		/>
	</div>

	<StatsCard
		title={t('analytics.game_stats.per_day')}
		{loading}
		error={data.error}
		{empty}
		emptyText={t('analytics.game_stats.empty')}
		onretry={() => data.load(query)}
		exportable
	>
		<TimeChart
			labels={chart.labels}
			series={chart.series}
			format={(v) => formatNumber(v)}
			mode="lines"
			title={t('analytics.game_stats.per_day')}
		/>
	</StatsCard>

	<div class="grid gap-5 lg:grid-cols-2">
		<StatsCard title={t('analytics.game_stats.by_game')} {loading} {empty} skeleton="list">
			<BarList items={byGame} label={t('analytics.game_stats.by_game')} />
		</StatsCard>
		<StatsCard title={t('analytics.game_stats.by_level')} {loading} {empty} skeleton="list">
			<BarList items={byLevel} label={t('analytics.game_stats.by_level')} max={12} />
		</StatsCard>
	</div>

	<StatsCard
		title={t('analytics.game_stats.top_players')}
		subtitle={d?.anonymized ? t('analytics.game_stats.anonymized') : undefined}
		{loading}
		empty={!!d && players.length === 0}
		skeleton="list"
	>
		<BarList
			items={players}
			label={t('analytics.game_stats.top_players')}
			onselect={d?.anonymized ? undefined : onuser}
		/>
	</StatsCard>

	<div class="grid gap-5 lg:grid-cols-2">
		<StatsCard
			title={t('analytics.game_stats.eye_levels')}
			{loading}
			empty={!!d && (d.eye_accuracy ?? []).length === 0}
			skeleton="list"
		>
			<table class="w-full text-sm">
				<thead class="text-left text-neutral-400">
					<tr
						><th class="py-1 font-normal"></th><th class="font-normal"
							>{t('analytics.game_stats.accuracy')}</th
						><th class="font-normal">{t('analytics.game_stats.avg_zooms')}</th><th
							class="font-normal">{t('analytics.game_stats.avg_time')}</th
						></tr
					>
				</thead>
				<tbody>
					{#each d?.eye_accuracy ?? [] as r (r.difficulty)}
						<tr class="border-t border-white/5">
							<td class="py-1.5">{levelLabel('lisie-oko', r.difficulty)}</td>
							<td class="tabular-nums"
								>{formatPercent(
									r.rounds ? r.correct / r.rounds : 0
								)}{` (${r.correct}/${r.rounds})`}</td
							>
							<td class="tabular-nums">{formatNumber(r.avg_zooms, 1)}</td>
							<td class="tabular-nums">{formatDuration(r.avg_response_ms / 1000)}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</StatsCard>
		<StatsCard
			title={t('analytics.game_stats.hardest')}
			{loading}
			empty={!!d && hardest.length === 0}
			skeleton="list"
		>
			<BarList items={hardest} label={t('analytics.game_stats.hardest')} share={false} />
		</StatsCard>
	</div>

	<StatsCard
		title={t('analytics.game_stats.mistakes')}
		{loading}
		empty={!!d && (d.mistakes ?? []).length === 0}
		skeleton="list"
	>
		<ul class="flex flex-col gap-1.5 text-sm">
			{#each d?.mistakes ?? [] as m, i (i)}
				<li class="flex justify-between gap-3 border-b border-white/5 pb-1.5">
					<span class="min-w-0 truncate"
						>{t('analytics.game_stats.mistake', { title: m.title, answered: m.answered })}</span
					>
					<span class="shrink-0 text-neutral-400 tabular-nums">{formatNumber(m.times)}</span>
				</li>
			{/each}
		</ul>
	</StatsCard>
</div>
