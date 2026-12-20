<!--
  Faza 38 — "Gry": Lisek's own games (Flappy Fox, Długi Lis, Lisie Oko)
  with the player's records, the latest achievements and links to the
  achievements and the game settings. Faza 42: the content is `GamesHub`
  (sections that load and fail on their own).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import Icon from '$lib/components/Icon.svelte';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import GamesHub from '$lib/games/ui/GamesHub.svelte';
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

		<GamesHub />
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
</style>
