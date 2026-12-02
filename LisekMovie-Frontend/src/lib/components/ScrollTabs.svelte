<!--
  Faza 29 — a horizontal strip (tabs, navigation links) that scrolls
  without a scrollbar. Arrow buttons at either end scroll it by about two
  thirds of the visible width; each shows only while there is more to that
  side (updated on scroll, on resize and when items come or go). The edge
  fade shows the same thing and stays clear of the arrows. The current
  item (`aria-current="page"`) is scrolled into view when it changes.

  On touch screens (no hover) the arrows are hidden: the strip is swiped
  and the fade alone says there is more.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from './Icon.svelte';
	import { frameThrottle } from '$lib/util/frame';

	let {
		children,
		class: className = '',
		current = '',
		step = 0.65
	}: {
		children: Snippet;
		/** Classes of the scrolling row (gap, alignment, text). */
		class?: string;
		/** Changes when the current item does (e.g. the path), to bring it into view. */
		current?: string;
		/** Share of the visible width one arrow click scrolls. */
		step?: number;
	} = $props();

	let scroller = $state<HTMLElement>();
	let atStart = $state(true);
	let atEnd = $state(true);

	export function measure() {
		if (!scroller) return;
		atStart = scroller.scrollLeft <= 1;
		atEnd = scroller.scrollLeft + scroller.clientWidth >= scroller.scrollWidth - 1;
	}

	$effect(() => {
		if (!scroller) return;
		measure();
		// Faza 32: the arrows that `measure` shows or hides change the strip's
		// size; measuring inside the ResizeObserver callback looped ("ResizeObserver
		// loop completed with undelivered notifications"). Next frame instead.
		const later = frameThrottle(measure);
		const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(later.schedule);
		resize?.observe(scroller);
		const items = typeof MutationObserver === 'undefined' ? null : new MutationObserver(later.schedule);
		items?.observe(scroller, { childList: true, subtree: true, characterData: true });
		window.addEventListener('resize', later.schedule);
		return () => {
			resize?.disconnect();
			items?.disconnect();
			window.removeEventListener('resize', later.schedule);
			later.cancel();
		};
	});

	$effect(() => {
		void current;
		const active = scroller?.querySelector<HTMLElement>('[aria-current="page"]');
		active?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
		measure();
	});

	function scrollBy(direction: -1 | 1) {
		if (!scroller) return;
		scroller.scrollBy({ left: direction * Math.max(80, scroller.clientWidth * step), behavior: 'smooth' });
	}

	const fade = '2rem';
	const mask = $derived(
		atStart && atEnd
			? 'none'
			: `linear-gradient(to right, ${atStart ? '#000' : 'transparent'} 0, #000 ${fade}, #000 calc(100% - ${fade}), ${atEnd ? '#000' : 'transparent'} 100%)`
	);

	const arrow =
		'scroll-tabs-arrow z-10 grid size-8 shrink-0 place-items-center self-center rounded-full text-neutral-300 transition-colors hover:bg-white/10 hover:text-gold focus-visible:bg-white/15 focus-visible:text-gold focus-visible:outline focus-visible:outline-2 focus-visible:outline-gold';
</script>

<div class="flex min-w-0 items-stretch">
	{#if !atStart}
		<button type="button" class={arrow} aria-label={t('nav.scroll_left')} data-testid="scroll-left" onclick={() => scrollBy(-1)}>
			<Icon name="chevron_left" class="size-5" />
		</button>
	{/if}
	<div bind:this={scroller} onscroll={measure} class="scroll-tabs flex min-w-0 flex-1 overflow-x-auto {className}" style:--tabs-mask={mask}>
		{@render children()}
	</div>
	{#if !atEnd}
		<button type="button" class={arrow} aria-label={t('nav.scroll_right')} data-testid="scroll-right" onclick={() => scrollBy(1)}>
			<Icon name="chevron_right" class="size-5" />
		</button>
	{/if}
</div>

<style>
	/* No scrollbar anywhere; swipe and wheel still scroll. */
	.scroll-tabs {
		scrollbar-width: none;
		-ms-overflow-style: none;
		-webkit-overflow-scrolling: touch;
		overscroll-behavior-x: contain;
		scroll-behavior: smooth;
		-webkit-mask-image: var(--tabs-mask);
		mask-image: var(--tabs-mask);
	}
	.scroll-tabs::-webkit-scrollbar {
		display: none;
	}
	@media (hover: none) {
		.scroll-tabs-arrow {
			display: none;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.scroll-tabs {
			scroll-behavior: auto;
		}
	}
</style>
