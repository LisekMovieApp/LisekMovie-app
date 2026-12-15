<!--
  Faza 38/40 — "Moje osiągnięcia": every achievement grouped by category
  (Flappy Fox, Długi Lis, Lisie Oko, streaks, time of day, across games),
  with its tier (bronze … platinum, legendary), rarity among players,
  progress towards it ("212 of 365"), the date it was earned, and the skins
  and themes they unlock. Secret achievements show "???" until earned.
  The server sends ids and numbers only; every text comes from i18n
  (`games.ach.<id>.name/description`).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import { fetchMe, fetchMeta, type MeResponse, type MetaResponse } from '$lib/games/engine/api';
	import { formatDateTime } from '$lib/stats/format';
	import {
		achievementDescription,
		achievementName,
		cosmeticName,
		formatNumber
	} from '$lib/games/ui/labels';

	let meta = $state<MetaResponse | null>(null);
	let me = $state<MeResponse | null>(null);
	let failed = $state(false);
	type Filter = 'all' | 'got' | 'missing';
	let filter = $state<Filter>('all');

	onMount(() => {
		const token = getSessionCookieClientSide() ?? '';
		Promise.all([fetchMeta(token), fetchMe(token)])
			.then(([m, mine]) => {
				meta = m;
				me = mine;
			})
			.catch(() => (failed = true));
	});

	const CATEGORIES = ['flappy', 'snake', 'eye', 'streaks', 'time', 'meta'] as const;
	const FILTERS: Filter[] = ['all', 'got', 'missing'];
	const unlockedAt = (key: string) =>
		me?.achievements.find((a) => a.achievement === key)?.unlocked_at;
	const total = $derived(meta?.achievements.filter((a) => !a.secret).length ?? 0);
	const got = $derived(
		meta?.achievements.filter((a) => !a.secret && unlockedAt(a.key)).length ?? 0
	);
	const secretTotal = $derived(meta?.achievements.filter((a) => a.secret).length ?? 0);
	const secretGot = $derived(
		meta?.achievements.filter((a) => a.secret && unlockedAt(a.key)).length ?? 0
	);
	const shown = (category: string) =>
		(meta?.achievements ?? []).filter((a) => {
			if (a.category !== category) return false;
			const at = !!unlockedAt(a.key);
			return filter === 'all' || (filter === 'got' ? at : !at);
		});
</script>

<svelte:head><title>{t('games.achievements.title')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 pt-24 pb-16 text-white">
	<div class="mx-auto max-w-5xl">
		<a
			href={resolve('/games')}
			class="mb-4 inline-flex items-center gap-1.5 text-sm text-neutral-400 hover:text-white"
			><Icon name="back" class="size-4" />{t('games.back')}</a
		>
		<h1 class="flex items-center gap-3 text-3xl font-bold">
			<GameIcon name="trophy" class="size-8 text-gold" />{t('games.achievements.title')}
		</h1>
		{#if failed}
			<p class="mt-6 text-neutral-300" role="alert">{t('games.load_failed')}</p>
		{:else if !meta || !me}
			<p class="mt-6 text-neutral-400">{t('common.loading')}</p>
		{:else}
			<p class="mt-2 text-neutral-300">
				{t('games.achievements.count', { got: formatNumber(got), total: formatNumber(total) })}
				<span class="ml-2 text-sm text-neutral-400"
					>{t('games.achievements.secret_count', {
						got: formatNumber(secretGot),
						total: formatNumber(secretTotal)
					})}</span
				>
			</p>
			<div
				class="mt-2 h-2 overflow-hidden rounded-full bg-white/10"
				role="progressbar"
				aria-valuemin={0}
				aria-valuemax={total}
				aria-valuenow={got}
				aria-label={t('games.achievements.title')}
			>
				<div
					class="h-full rounded-full bg-gold"
					style:width={`${total ? (got / total) * 100 : 0}%`}
				></div>
			</div>
			<div
				class="mt-4 flex flex-wrap gap-2"
				role="radiogroup"
				aria-label={t('games.achievements.filter')}
			>
				{#each FILTERS as f (f)}
					<button
						type="button"
						role="radio"
						aria-checked={filter === f}
						class="rounded-full border px-3 py-1 text-sm {filter === f
							? 'border-gold bg-gold/15 text-white'
							: 'border-white/15 text-neutral-300 hover:text-white'}"
						onclick={() => (filter = f)}
						data-testid="ach-filter-{f}">{t(`games.achievements.filter_${f}`)}</button
					>
				{/each}
			</div>
			{#each CATEGORIES as c (c)}
				{@const list = shown(c)}
				{#if list.length}
					<section class="mt-8" data-testid="ach-category-{c}">
						<h2 class="text-xl font-semibold">{t(`games.achievements.categories.${c}`)}</h2>
						<ul class="mt-3 grid gap-3 sm:grid-cols-2">
							{#each list as a (a.key)}
								{@const at = unlockedAt(a.key)}
								{@const hidden = a.secret && !at}
								{@const value = me.progress[a.metric]}
								<li
									class="flex items-center gap-3 rounded-xl border p-3 {at
										? 'border-gold/40 bg-gold/[0.06]'
										: 'border-white/10 bg-white/[0.02]'}"
									data-testid="achievement"
									data-key={a.key}
									data-secret={hidden ? 'hidden' : undefined}
								>
									<span class="tier tier-{a.tier} {at ? '' : 'locked'}"
										><GameIcon name={at ? a.icon : 'lock'} class="size-5" /></span
									>
									<div class="min-w-0 flex-1">
										<p class="font-medium">
											{achievementName(a.key, hidden)}
											<span class="ml-1 text-xs text-tier-{a.tier}"
												>{t(`games.achievements.tiers.${a.tier}`)}</span
											>
										</p>
										<p class="text-xs text-neutral-400">{achievementDescription(a.key, hidden)}</p>
										{#if at}
											<p class="mt-1 text-xs text-gold">
												{t('games.achievements.unlocked', { when: formatDateTime(at) })}
											</p>
										{:else if !hidden && value !== undefined && a.threshold > 1}
											<div class="mt-1.5 flex items-center gap-2">
												<div
													class="h-1.5 flex-1 overflow-hidden rounded-full bg-white/10"
													role="progressbar"
													aria-valuemin={0}
													aria-valuemax={a.threshold}
													aria-valuenow={Math.min(value, a.threshold)}
													aria-label={t('games.achievements.progress', {
														value: formatNumber(Math.min(value, a.threshold)),
														target: formatNumber(a.threshold)
													})}
												>
													<div
														class="h-full bg-gold/70"
														style:width={`${Math.min(100, (value / a.threshold) * 100)}%`}
													></div>
												</div>
												<span class="text-xs text-neutral-400 tabular-nums"
													>{formatNumber(Math.min(value, a.threshold))}/{formatNumber(
														a.threshold
													)}</span
												>
											</div>
										{/if}
										<p class="mt-1 text-[11px] text-neutral-500">
											{a.rarity == null
												? t('games.achievements.rarity_unknown')
												: t('games.achievements.rarity', {
														percent: formatNumber(Math.round(a.rarity * 10) / 10)
													})}
										</p>
									</div>
								</li>
							{/each}
						</ul>
					</section>
				{/if}
			{/each}
			<section class="mt-10">
				<h2 class="text-xl font-semibold">{t('games.achievements.rewards')}</h2>
				<p class="mt-1 text-sm text-neutral-400">{t('games.achievements.rewards_hint')}</p>
				<ul class="mt-3 grid gap-2 sm:grid-cols-3">
					{#each meta.cosmetics as c (c.key)}
						{@const free = !c.unlocked_by || !!unlockedAt(c.unlocked_by)}
						<li
							class="flex items-center gap-2 rounded-lg border border-white/10 p-2.5 text-sm {free
								? ''
								: 'opacity-60'}"
						>
							<GameIcon
								name={free ? (c.kind === 'skin' ? 'fox' : 'star') : 'lock'}
								class="size-4 text-gold"
							/>
							<span>{cosmeticName(c.key)}</span>
							<span class="ml-auto text-xs text-neutral-400">{t(`games.settings.${c.kind}`)}</span>
						</li>
					{/each}
				</ul>
			</section>
		{/if}
	</div>
</main>

<style>
	.tier {
		display: flex;
		height: 2.75rem;
		width: 2.75rem;
		flex-shrink: 0;
		align-items: center;
		justify-content: center;
		border-radius: 9999px;
		border: 2px solid currentColor;
	}
	.tier-bronze,
	.text-tier-bronze {
		color: #d08a54;
	}
	.tier-silver,
	.text-tier-silver {
		color: #d6dbe4;
	}
	.tier-gold,
	.text-tier-gold {
		color: #e8c65a;
	}
	.tier-platinum,
	.text-tier-platinum {
		color: #9fe3e8;
	}
	.tier-legendary,
	.text-tier-legendary {
		color: #d79bff;
	}
	.tier-legendary {
		box-shadow: 0 0 12px rgb(215 155 255 / 0.45);
	}
	.locked {
		color: #6b6b6b;
		border-style: dashed;
		box-shadow: none;
	}
</style>
