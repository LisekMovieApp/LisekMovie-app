<!--
  Faza 38 — Długi Lis: snake with a long fox. Levels from Łatwy (walls let
  you through) to Koszmar (rocks, rising speed); modes Klasyczny, Bez
  ścian, Z przeszkodami, Maraton and Czasowy (3 minutes).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import Icon from '$lib/components/Icon.svelte';
	import GameStage from '$lib/games/ui/GameStage.svelte';
	import GameShell from '$lib/games/ui/GameShell.svelte';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import { SnakeDriver } from '$lib/games/snake/driver';
	import { TIMED_TICKS } from '$lib/games/snake/sim';
	import { gameSettings } from '$lib/games/engine/settings.svelte';
	import { device } from '$lib/games/engine/device.svelte';
	import { prefersReducedMotion } from '$lib/games/engine/canvas';

	const driver = new SnakeDriver(() => ({
		skin: gameSettings.value.skin,
		theme: gameSettings.value.theme,
		colorblind: gameSettings.value.colorblind,
		reduced: gameSettings.value.reduced_motion || prefersReducedMotion(),
		low: device.low
	}));

	let info = $state({ length: 3, golden: false, shield: false, slow: false, left: -1 });
	onMount(() => {
		const timer = setInterval(() => {
			const g = driver.game;
			info = {
				length: g.body.length,
				golden: g.golden > 0,
				shield: g.shield,
				slow: g.slow > 0,
				left: g.timed ? Math.max(0, Math.ceil((TIMED_TICKS - g.tick) / 60)) : -1
			};
		}, 150);
		return () => clearInterval(timer);
	});
</script>

<svelte:head><title>{t('games.names.dlugi_lis')} · LisekMovie</title></svelte:head>

<GameShell label={t('games.names.dlugi_lis')}>
	<div>
		<a
			href={resolve('/games')}
			class="inline-flex items-center gap-1.5 text-sm text-neutral-400 hover:text-white"
			><Icon name="back" class="size-4" />{t('games.back')}</a
		>
	</div>
	<GameStage
		game="dlugi-lis"
		title={t('games.names.dlugi_lis')}
		subtitle={t('games.snake.subtitle')}
		{driver}
		music="snake"
		difficulties={['easy', 'normal', 'hard', 'nightmare']}
		modes={['classic', 'nowalls', 'obstacles', 'marathon', 'timed']}
		help={t('games.snake.help')}
	>
		{#snippet hud()}
			<p class="mt-0.5 flex items-center gap-2 text-xs text-neutral-200">
				<span class="inline-flex items-center gap-1"
					><GameIcon name="tail" class="size-3.5 text-gold" />{t('games.snake.length', {
						length: info.length
					})}</span
				>
				{#if info.left >= 0}<span class="inline-flex items-center gap-1"
						><GameIcon name="clock" class="size-3.5" />{info.left}</span
					>{/if}
				{#if info.golden}<GameIcon name="star" class="size-3.5 text-gold" />{/if}
				{#if info.shield}<GameIcon name="shield" class="size-3.5 text-sky-300" />{/if}
				{#if info.slow}<GameIcon name="clock" class="size-3.5 text-violet-300" />{/if}
			</p>
		{/snippet}
	</GameStage>
</GameShell>
