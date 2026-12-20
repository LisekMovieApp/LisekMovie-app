<!--
  Faza 38 — "Gry": Lisek's own games (Flappy Fox, Długi Lis, Lisie Oko)
  with the player's records and the latest achievements.
  Faza 42: the two halves load on their own. The games and their play
  buttons come from /api/games/meta; the records and achievements from
  /api/games/me. If one fails, only its section says so (with "try again"
  and details for the administrator); the games can still be played.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { resolve } from '$app/paths';
	import Icon from '$lib/components/Icon.svelte';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import { fetchMe, fetchMeta, type MeResponse, type MetaResponse } from '$lib/games/engine/api';
	import {
		achievementDescription,
		achievementName,
		levelLabel,
		modeLabel,
		rememberAchievements
	} from './labels';
	import { bestRecord, failure, recentAchievements, scoreText, type SectionFailure } from './hub';
	import SectionError from './SectionError.svelte';

	/** The session; read from the cookie when not given (tests pass one). */
	let { token: given = null }: { token?: string | null } = $props();
	let token = '';

	let meta = $state<MetaResponse | null>(null);
	let me = $state<MeResponse | null>(null);
	let metaLoading = $state(true);
	let meLoading = $state(true);
	let metaFailure = $state<SectionFailure | null>(null);
	let meFailure = $state<SectionFailure | null>(null);

	const CARDS = [
		{ key: 'flappy-fox', href: '/games/flappy-fox', icon: 'balloon', accent: 'from-amber-500/25' },
		{ key: 'dlugi-lis', href: '/games/dlugi-lis', icon: 'tail', accent: 'from-orange-600/25' },
		{ key: 'lisie-oko', href: '/games/lisie-oko', icon: 'eye', accent: 'from-sky-500/20' }
	] as const;

	function loadMeta() {
		metaLoading = true;
		metaFailure = null;
		fetchMeta(token)
			.then((m) => {
				meta = m;
				rememberAchievements(m.achievements);
			})
			.catch((e) => (metaFailure = failure(e, '/api/games/meta')))
			.finally(() => (metaLoading = false));
	}

	function loadMe() {
		meLoading = true;
		meFailure = null;
		fetchMe(token)
			.then((mine) => (me = mine))
			.catch((e) => (meFailure = failure(e, '/api/games/me')))
			.finally(() => (meLoading = false));
	}

	onMount(() => {
		token = given ?? getSessionCookieClientSide() ?? '';
		loadMeta();
		loadMe();
	});

	// Without the list (it failed), the games are offered: their pages check for themselves.
	const enabled = (key: string) =>
		meta ? meta.games.some((g) => g.key === key && g.enabled) : true;
	const recent = $derived(recentAchievements(me?.achievements, meta?.achievements));
</script>

{#if metaFailure}
	<SectionError
		message={t('games.load_failed')}
		failure={metaFailure}
		onretry={loadMeta}
		testid="games-list-error"
	/>
{/if}
{#if meFailure}
	<SectionError
		message={t('games.me_failed')}
		failure={meFailure}
		onretry={loadMe}
		testid="games-me-error"
	/>
{/if}

{#if metaLoading && !meta}
	<p class="mt-10 text-neutral-400">{t('common.loading')}</p>
{:else}
	<div class="mt-8 grid gap-5 md:grid-cols-3" data-testid="games-list">
		{#each CARDS as c (c.key)}
			{@const on = enabled(c.key)}
			{@const b = bestRecord(me?.records, c.key)}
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
				{#if meLoading && !me}
					<p class="mt-3 text-sm text-neutral-500">{t('common.loading')}</p>
				{:else if b}
					<p class="mt-3 text-sm text-neutral-400" data-testid="best-{c.key}">
						{t('games.your_best', {
							score: scoreText(b.best),
							level: levelLabel(c.key, b.difficulty),
							mode: modeLabel(c.key, b.mode)
						})}
					</p>
				{:else if me}
					<p class="mt-3 text-sm text-neutral-500">{t('games.not_played')}</p>
				{:else}
					<p class="mt-3 text-sm text-neutral-500" data-testid="best-{c.key}">—</p>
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
		{#if meLoading && !me}
			<p class="mt-2 text-sm text-neutral-400">{t('common.loading')}</p>
		{:else if recent.length === 0}
			<p class="mt-2 text-sm text-neutral-400">
				{me ? t('games.achievements.none_yet') : '—'}
			</p>
		{:else}
			<ul class="mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
				{#each recent as a (a.key)}
					<li class="flex items-center gap-3 rounded-xl border border-white/10 bg-white/[0.03] p-3">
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

<style>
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
