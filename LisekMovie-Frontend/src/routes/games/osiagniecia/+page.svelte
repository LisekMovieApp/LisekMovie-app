<!--
  Faza 38 — "Moje osiągnięcia": every achievement with its tier (brąz,
  srebro, złoto), progress towards it, the date it was earned, and the
  skins and themes they unlock.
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

	let meta = $state<MetaResponse | null>(null);
	let me = $state<MeResponse | null>(null);
	let failed = $state(false);

	onMount(() => {
		const token = getSessionCookieClientSide() ?? '';
		Promise.all([fetchMeta(token), fetchMe(token)])
			.then(([m, mine]) => {
				meta = m;
				me = mine;
			})
			.catch(() => (failed = true));
	});

	const GROUPS = ['flappy-fox', 'dlugi-lis', 'lisie-oko', 'all'];
	const unlockedAt = (key: string) =>
		me?.achievements.find((a) => a.achievement === key)?.unlocked_at;
	const total = $derived(meta?.achievements.length ?? 0);
	const got = $derived(me?.achievements.length ?? 0);
	const groupName = (g: string) =>
		g === 'all' ? t('games.achievements.general') : t(`games.names.${g.replace('-', '_')}`);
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
			<p class="mt-2 text-neutral-300">{t('games.achievements.count', { got, total })}</p>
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
			{#each GROUPS as g (g)}
				<section class="mt-8">
					<h2 class="text-xl font-semibold">{groupName(g)}</h2>
					<ul class="mt-3 grid gap-3 sm:grid-cols-2">
						{#each meta.achievements.filter((a) => a.game === g) as a (a.key)}
							{@const at = unlockedAt(a.key)}
							{@const value = me.progress[a.metric] ?? 0}
							<li
								class="flex items-center gap-3 rounded-xl border p-3 {at
									? 'border-gold/40 bg-gold/[0.06]'
									: 'border-white/10 bg-white/[0.02]'}"
								data-testid="achievement"
							>
								<span class="tier tier-{a.tier} {at ? '' : 'locked'}"
									><GameIcon name={at ? a.icon : 'lock'} class="size-5" /></span
								>
								<div class="min-w-0 flex-1">
									<p class="font-medium">
										{a.title}
										<span class="ml-1 text-xs text-neutral-400"
											>{t(`games.achievements.tiers.${a.tier}`)}</span
										>
									</p>
									<p class="text-xs text-neutral-400">{a.description}</p>
									{#if at}
										<p class="mt-1 text-xs text-gold">
											{t('games.achievements.unlocked', { when: formatDateTime(at) })}
										</p>
									{:else}
										<div class="mt-1.5 flex items-center gap-2">
											<div class="h-1.5 flex-1 overflow-hidden rounded-full bg-white/10">
												<div
													class="h-full bg-gold/70"
													style:width={`${Math.min(100, (value / a.threshold) * 100)}%`}
												></div>
											</div>
											<span class="text-xs text-neutral-400 tabular-nums"
												>{Math.min(value, a.threshold)}/{a.threshold}</span
											>
										</div>
									{/if}
								</div>
							</li>
						{/each}
					</ul>
				</section>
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
							<span>{c.name}</span>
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
	.tier-bronze {
		color: #d08a54;
	}
	.tier-silver {
		color: #d6dbe4;
	}
	.tier-gold {
		color: #e8c65a;
	}
	.locked {
		color: #6b6b6b;
		border-style: dashed;
	}
</style>
