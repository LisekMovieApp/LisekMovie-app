<!--
  Faza 38 — "Gry": Lisek's own games (Flappy Fox, Długi Lis, Lisie Oko)
  with the player's records, the latest achievements and links to the
  achievements and the game settings.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import { fetchMe, fetchMeta, type MeResponse, type MetaResponse } from '$lib/games/engine/api';
	import {
		achievementDescription,
		achievementName,
		levelLabel,
		modeLabel,
		rememberAchievements
	} from '$lib/games/ui/labels';

	let meta = $state<MetaResponse | null>(null);
	let me = $state<MeResponse | null>(null);
	let loading = $state(true);
	let failed = $state(false);

	const CARDS = [
		{ key: 'flappy-fox', href: '/games/flappy-fox', icon: 'balloon', accent: 'from-amber-500/25' },
		{ key: 'dlugi-lis', href: '/games/dlugi-lis', icon: 'tail', accent: 'from-orange-600/25' },
		{ key: 'lisie-oko', href: '/games/lisie-oko', icon: 'eye', accent: 'from-sky-500/20' }
	] as const;

	onMount(() => {
		const token = getSessionCookieClientSide() ?? '';
		Promise.all([fetchMeta(token), fetchMe(token)])
			.then(([m, mine]) => {
				meta = m;
				me = mine;
				rememberAchievements(m.achievements);
			})
			.catch(() => (failed = true))
			.finally(() => (loading = false));
	});

	const enabled = (key: string) => meta?.games.some((g) => g.key === key && g.enabled) ?? false;
	const best = (key: string) => {
		const rows = (me?.records ?? [])
			.filter((r) => r.game_key === key)
			.sort((a, b) => b.best - a.best);
		return rows[0];
	};
	const recent = $derived(
		[...(me?.achievements ?? [])]
			.sort((a, b) => b.unlocked_at.localeCompare(a.unlocked_at))
			.slice(0, 6)
			.map((u) => meta?.achievements.find((a) => a.key === u.achievement))
			.filter((a) => a !== undefined)
	);
</script>

<svelte:head><title>{t('games.title')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 pt-24 pb-16 text-white">
	<div class="mx-auto max-w-6xl">
		<header class="flex flex-wrap items-end justify-between gap-4">
			<div>
				<h1 class="flex items-center gap-3 text-3xl font-bold sm:text-4xl">
					<GameIcon name="controller" class="size-8 text-gold" />{t('games.title')}
				</h1>
				<p class="mt-1 text-neutral-400">{t('games.subtitle')}</p>
			</div>
			<nav class="flex gap-2" aria-label={t('games.title')}>
				<a href={resolve('/games/osiagniecia')} class="btn-ghost"
					><GameIcon name="trophy" class="size-4" />{t('games.achievements.title')}</a
				>
				<a href={resolve('/games/ustawienia')} class="btn-ghost"
					><Icon name="settings" class="size-4" />{t('games.settings.title')}</a
				>
			</nav>
		</header>

		{#if loading}
			<p class="mt-10 text-neutral-400">{t('common.loading')}</p>
		{:else if failed}
			<p class="mt-10 text-neutral-300" role="alert">{t('games.load_failed')}</p>
		{:else}
			<div class="mt-8 grid gap-5 md:grid-cols-3">
				{#each CARDS as c (c.key)}
					{@const on = enabled(c.key)}
					{@const b = best(c.key)}
					<article
						class="group relative overflow-hidden rounded-2xl border border-white/10 bg-gradient-to-br {c.accent} to-black/60 p-5 transition-transform duration-200 hover:-translate-y-0.5 hover:border-gold/40 motion-reduce:hover:translate-y-0 {on
							? ''
							: 'opacity-60'}"
					>
						<GameIcon name={c.icon} class="size-12 text-gold" />
						<h2 class="mt-4 text-2xl font-semibold">
							{t(`games.names.${c.key.replace('-', '_')}`)}
						</h2>
						<p class="mt-1 min-h-12 text-sm text-neutral-300">
							{t(`games.blurb.${c.key.replace('-', '_')}`)}
						</p>
						{#if b}
							<p class="mt-3 text-sm text-neutral-400">
								{t('games.your_best', {
									score: b.best,
									level: levelLabel(c.key, b.difficulty),
									mode: modeLabel(c.key, b.mode)
								})}
							</p>
						{:else}
							<p class="mt-3 text-sm text-neutral-500">{t('games.not_played')}</p>
						{/if}
						{#if on}
							<a
								href={resolve(c.href)}
								class="mt-5 inline-flex items-center gap-2 rounded-xl bg-gold px-4 py-2.5 font-semibold text-black hover:brightness-110"
								data-testid="open-{c.key}"
							>
								<Icon name="play" class="size-5" />{t('games.play')}
							</a>
						{:else}
							<p class="mt-5 inline-flex items-center gap-2 text-sm text-neutral-400">
								<GameIcon name="lock" class="size-4" />{t('games.game_disabled')}
							</p>
						{/if}
					</article>
				{/each}
			</div>

			<section class="mt-10">
				<h2 class="text-xl font-semibold">{t('games.recent_achievements')}</h2>
				{#if recent.length === 0}
					<p class="mt-2 text-sm text-neutral-400">{t('games.achievements.none_yet')}</p>
				{:else}
					<ul class="mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
						{#each recent as a (a.key)}
							<li
								class="flex items-center gap-3 rounded-xl border border-white/10 bg-white/[0.03] p-3"
							>
								<span class="tier tier-{a.tier}"><GameIcon name={a.icon} class="size-5" /></span>
								<span
									><span class="block font-medium">{achievementName(a.key)}</span><span
										class="block text-xs text-neutral-400">{achievementDescription(a.key)}</span
									></span
								>
							</li>
						{/each}
					</ul>
				{/if}
			</section>
		{/if}
	</div>
</main>

<style>
	.btn-ghost {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
		border-radius: 0.75rem;
		border: 1px solid rgba(255, 255, 255, 0.12);
		padding: 0.5rem 0.9rem;
		font-size: 0.9rem;
		color: #e5e5e5;
	}
	.btn-ghost:hover {
		border-color: rgba(189, 162, 77, 0.5);
		color: #fff;
	}
	.tier {
		display: flex;
		height: 2.5rem;
		width: 2.5rem;
		flex-shrink: 0;
		align-items: center;
		justify-content: center;
		border-radius: 9999px;
	}
	.tier-bronze {
		background: rgba(176, 112, 60, 0.25);
		color: #d08a54;
	}
	.tier-silver {
		background: rgba(200, 205, 215, 0.18);
		color: #d6dbe4;
	}
	.tier-gold {
		background: rgba(189, 162, 77, 0.25);
		color: #e8c65a;
	}
</style>
