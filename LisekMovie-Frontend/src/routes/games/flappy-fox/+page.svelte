<!--
  Faza 38 — Flappy Fox: a fox with a balloon backpack flies through the
  forest. Levels from Łatwy to Koszmar (moving obstacles, wind), classic
  or extended (feathers, combo, power-ups). Scores are replayed by the
  server before they count.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import Icon from '$lib/components/Icon.svelte';
	import GameStage from '$lib/games/ui/GameStage.svelte';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import { FlappyDriver } from '$lib/games/flappy/driver';
	import { gameSettings } from '$lib/games/engine/settings.svelte';
	import { prefersReducedMotion } from '$lib/games/engine/canvas';

	const driver = new FlappyDriver(() => ({
		skin: gameSettings.value.skin,
		theme: gameSettings.value.theme,
		colorblind: gameSettings.value.colorblind,
		reduced: gameSettings.value.reduced_motion || prefersReducedMotion(),
		title: false
	}));

	let info = $state({
		feathers: 0,
		combo: 0,
		shield: false,
		slow: false,
		magnet: false,
		extended: false
	});
	onMount(() => {
		const timer = setInterval(() => {
			const g = driver.game;
			info = {
				feathers: g.coins,
				combo: g.combo,
				shield: g.shield,
				slow: g.slow > 0,
				magnet: g.magnet > 0,
				extended: g.extended
			};
		}, 120);
		return () => clearInterval(timer);
	});
</script>

<svelte:head><title>{t('games.names.flappy_fox')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 pt-24 pb-12 text-white">
	<div class="mx-auto max-w-[110rem]">
		<a
			href={resolve('/games')}
			class="mb-4 inline-flex items-center gap-1.5 text-sm text-neutral-400 hover:text-white"
			><Icon name="back" class="size-4" />{t('games.back')}</a
		>
		<GameStage
			game="flappy-fox"
			title={t('games.names.flappy_fox')}
			subtitle={t('games.flappy.subtitle')}
			{driver}
			music="flappy"
			difficulties={['easy', 'normal', 'hard', 'nightmare']}
			modes={['classic', 'extended']}
			help={t('games.flappy.help')}
		>
			{#snippet hud()}
				{#if info.extended}
					<p class="mt-0.5 flex items-center gap-2 text-xs text-neutral-200">
						<span class="inline-flex items-center gap-1"
							><GameIcon name="feather" class="size-3.5 text-gold" />{info.feathers}</span
						>
						{#if info.combo > 0}<span class="text-gold"
								>{t('games.flappy.combo', { combo: info.combo })}</span
							>{/if}
						{#if info.shield}<GameIcon name="shield" class="size-3.5 text-sky-300" />{/if}
						{#if info.slow}<GameIcon name="clock" class="size-3.5 text-violet-300" />{/if}
						{#if info.magnet}<GameIcon name="target" class="size-3.5 text-rose-300" />{/if}
					</p>
				{/if}
			{/snippet}
		</GameStage>
	</div>
</main>
