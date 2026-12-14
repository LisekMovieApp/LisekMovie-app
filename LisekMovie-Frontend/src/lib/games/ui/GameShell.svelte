<!--
  Faza 39 — the frame of a game page: exactly the window's height (dvh)
  under the app's navbar, inside the safe areas (notch, home bar), never
  taller. What does not fit scrolls inside its own box, never the page.
  In TV mode (`html[data-games-tv="1"]`) it keeps an overscan margin and
  uses bigger type.
-->
<script lang="ts">
	import { onMount, type Snippet } from 'svelte';
	import { device } from '../engine/device.svelte';

	let { children, label }: { children: Snippet; label?: string } = $props();

	onMount(() => {
		device.load();
		// The safe areas (notch, home bar) only exist with viewport-fit=cover;
		// only game pages ask for it (the rest of the app is not laid out for it).
		const meta = document.querySelector<HTMLMetaElement>('meta[name="viewport"]');
		const before = meta?.content;
		if (meta && before && !before.includes('viewport-fit'))
			meta.content = `${before}, viewport-fit=cover`;
		return () => {
			if (meta && before !== undefined) meta.content = before;
			delete document.documentElement.dataset.gamesTv;
		};
	});

	$effect(() => {
		document.documentElement.dataset.gamesTv = device.tvOn ? '1' : '0';
	});
</script>

<main class="game-shell" aria-label={label}>
	{@render children()}
</main>

<style>
	.game-shell {
		--nav-h: 4rem;
		--gap: clamp(0.5rem, 1.4vmin, 1.5rem);
		box-sizing: border-box;
		height: 100vh;
		height: 100dvh;
		display: flex;
		flex-direction: column;
		gap: var(--gap);
		overflow: hidden;
		overscroll-behavior: none;
		padding-top: calc(var(--nav-h) + env(safe-area-inset-top, 0px) + clamp(0.25rem, 1.2vh, 1rem));
		padding-bottom: max(clamp(0.5rem, 1.6vh, 1.25rem), env(safe-area-inset-bottom, 0px));
		padding-left: max(clamp(0.5rem, 2vw, 2.5rem), env(safe-area-inset-left, 0px));
		padding-right: max(clamp(0.5rem, 2vw, 2.5rem), env(safe-area-inset-right, 0px));
		background: var(--color-base, #000);
		color: #fff;
	}
	@media (min-width: 768px) {
		.game-shell {
			--nav-h: 4.5rem;
		}
	}
	/* TV: an overscan margin (old sets crop the picture's edges) and bigger type. */
	:global(html[data-games-tv='1']) .game-shell {
		padding: calc(var(--nav-h) + 3vh) 4vw 4vh;
		font-size: 1.15rem;
	}
	/* TV: big, high-contrast focus on everything that takes it. */
	:global(html[data-games-tv='1']) .game-shell :global(:focus-visible) {
		outline: 4px solid #f2cf6a;
		outline-offset: 4px;
		box-shadow: 0 0 0 8px rgba(242, 207, 106, 0.25);
	}
	:global(html[data-games-tv='1']) .game-shell :global(button),
	:global(html[data-games-tv='1']) .game-shell :global(select),
	:global(html[data-games-tv='1']) .game-shell :global(input) {
		min-height: 3rem;
		font-size: 1.1rem;
	}
</style>
