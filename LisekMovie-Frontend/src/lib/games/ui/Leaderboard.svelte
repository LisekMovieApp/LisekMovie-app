<!--
  Faza 38 — a leaderboard: one game, level and mode, over a period (today,
  week, month, all time), with avatars and the players' latest badges.
  The player's own place is shown even outside the top.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { fetchBoard, type BoardResponse } from '../engine/api';
	import GameIcon from '../GameIcon.svelte';
	import { achievementIcon, achievementName, findAchievement, formatNumber } from './labels';

	let {
		token,
		game,
		difficulty,
		mode,
		refresh = 0,
		periods = ['today', 'week', 'month', 'all'],
		initialPeriod = 'all'
	}: {
		token: string;
		game: string;
		difficulty: string;
		mode: string;
		/** Bump to reload (after a game). */
		refresh?: number;
		periods?: string[];
		initialPeriod?: string;
	} = $props();

	// Starts at `initialPeriod`; the player can switch.
	let period = $derived(initialPeriod);
	let data = $state<BoardResponse | null>(null);
	let failed = $state(false);
	let loading = $state(true);

	$effect(() => {
		void refresh;
		const p = period;
		let alive = true;
		loading = true;
		failed = false;
		fetchBoard(token, game, difficulty, mode, p, 10)
			.then((d) => {
				if (alive) data = d;
			})
			.catch(() => {
				if (alive) failed = true;
			})
			.finally(() => {
				if (alive) loading = false;
			});
		return () => {
			alive = false;
		};
	});

	const mineInTop = $derived(!!data?.me && data.rows.some((r) => r.user_id === data?.me?.user_id));
</script>

<section class="rounded-2xl border border-white/10 bg-black/40 p-4" aria-labelledby="board-{game}">
	<h2 id="board-{game}" class="flex items-center gap-2 text-lg font-semibold">
		<GameIcon name="trophy" class="size-5 text-gold" />{t('games.board.title')}
	</h2>
	<div class="mt-3 flex flex-wrap gap-1" role="group" aria-label={t('games.board.period')}>
		{#each periods as p (p)}
			<button
				type="button"
				class="rounded-full px-3 py-1 text-xs transition-colors {period === p
					? 'bg-gold text-black'
					: 'bg-white/5 text-neutral-300 hover:bg-white/10'}"
				aria-pressed={period === p}
				onclick={() => (period = p)}>{t(`games.board.periods.${p}`)}</button
			>
		{/each}
	</div>
	{#if loading && !data}
		<p class="mt-4 text-sm text-neutral-400">{t('common.loading')}</p>
	{:else if failed}
		<p class="mt-4 text-sm text-neutral-400" role="alert">{t('games.board.failed')}</p>
	{:else if !data || data.rows.length === 0}
		<p class="mt-4 text-sm text-neutral-400">{t('games.board.empty')}</p>
	{:else}
		<ol class="mt-3 flex flex-col gap-1" data-testid="leaderboard">
			{#each data.rows as row (row.user_id)}
				{@render line(row, row.user_id === data.me?.user_id)}
			{/each}
			{#if data.me && !mineInTop}
				<li class="my-1 border-t border-dashed border-white/10" aria-hidden="true"></li>
				{@render line(data.me, true)}
			{/if}
		</ol>
	{/if}
</section>

{#snippet line(row: BoardResponse['rows'][number], mine: boolean)}
	<li
		class="flex items-center gap-3 rounded-lg px-2 py-1.5 {mine
			? 'bg-gold/15 ring-1 ring-gold/40'
			: ''}"
	>
		<span
			class="w-6 text-right text-sm tabular-nums {row.rank <= 3
				? 'font-semibold text-gold'
				: 'text-neutral-400'}">{row.rank}</span
		>
		{#if row.avatar_url}
			<img src={row.avatar_url} alt="" class="size-7 rounded-full object-cover" />
		{:else}
			<span
				class="flex size-7 items-center justify-center rounded-full bg-white/10 text-xs uppercase"
				>{row.username.slice(0, 1)}</span
			>
		{/if}
		<span class="min-w-0 flex-1 truncate text-sm">{row.username}</span>
		<span class="hidden gap-0.5 sm:flex" role="img" aria-label={t('games.board.badges')}>
			{#each row.badges as b (b)}<span
					class="badge badge-{findAchievement(b)?.tier ?? 'gold'}"
					title={achievementName(b)}
					data-testid="board-badge"><GameIcon name={achievementIcon(b)} class="size-3.5" /></span
				>{/each}
		</span>
		<span class="text-sm font-semibold tabular-nums">{formatNumber(row.score)}</span>
	</li>
{/snippet}

<style>
	.badge {
		color: #e8c65a;
	}
	.badge-bronze {
		color: #d08a54;
	}
	.badge-silver {
		color: #d6dbe4;
	}
	.badge-platinum {
		color: #9fe3e8;
	}
	.badge-legendary {
		color: #d79bff;
		filter: drop-shadow(0 0 3px rgb(215 155 255 / 0.6));
	}
</style>
