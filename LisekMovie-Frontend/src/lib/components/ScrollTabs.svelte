<!--
  Faza 29 — a horizontal strip (tabs, navigation links) that scrolls
  without a scrollbar. Arrow buttons at either end show while there is
  more to that side; the edge fade shows the same thing and stays clear
  of the arrows. The current item (`aria-current="page"`) is brought into
  view when it changes.

  Faza 36 — the arrows step by items, not by a share of the width
  (`scrollTabsMath.stepTarget`): the first item cut off on that side (and
  the next, when both fit) becomes fully visible, and the strip lands on
  an item's border. Our own animation (requestAnimationFrame, 260–420 ms
  by distance, ease-in-out) replaces the browser's `smooth`: another click
  while moving continues to the next target, a wheel, touch or drag stops
  it at once, and reduced motion jumps. The arrows always keep their place
  (they fade, they are never removed), so the strip's width — and the
  target — do not change under the animation. A tab focused with the
  keyboard comes into view the same way. The first position is set
  without animation.

  On touch screens (no hover) the arrows are hidden: the strip is swiped
  and the fade alone says there is more.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { onMount, tick } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from './Icon.svelte';
	import { frameThrottle } from '$lib/util/frame';
	import {
		ScrollAnimator,
		intoViewTarget,
		stepTarget,
		type Span,
		type Viewport
	} from './scrollTabsMath';

	let {
		children,
		class: className = '',
		current = ''
	}: {
		children: Snippet;
		/** Classes of the scrolling row (gap, alignment, text). */
		class?: string;
		/** Changes when the current item does (e.g. the path), to bring it into view. */
		current?: string;
	} = $props();

	let scroller = $state<HTMLElement>();
	let atStart = $state(true);
	let atEnd = $state(true);
	let mounted = false;
	let animator: ScrollAnimator | null = null;
	/** `scrollLeft` before a Tab key moved the focus (the browser jumps there itself). */
	let beforeFocus: number | null = null;

	const reduced = () =>
		typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

	function getAnimator(): ScrollAnimator | null {
		if (!scroller) return null;
		animator ??= new ScrollAnimator(
			scroller,
			{
				now: () => performance.now(),
				frame: (cb) => requestAnimationFrame(cb),
				cancel: (id) => cancelAnimationFrame(id)
			},
			reduced
		);
		return animator;
	}

	export function measure() {
		if (!scroller) return;
		atStart = scroller.scrollLeft <= 1;
		atEnd = scroller.scrollLeft + scroller.clientWidth >= scroller.scrollWidth - 1;
	}

	function view(): Viewport | null {
		if (!scroller) return null;
		const max = Math.max(0, scroller.scrollWidth - scroller.clientWidth);
		return { scroll: animator?.target ?? scroller.scrollLeft, width: scroller.clientWidth, max };
	}

	function spanOf(el: Element): Span {
		const box = scroller!.getBoundingClientRect();
		const rect = el.getBoundingClientRect();
		const start = rect.left - box.left + scroller!.scrollLeft;
		return { start, end: start + rect.width };
	}

	function spans(): Span[] {
		if (!scroller) return [];
		return [...scroller.children].filter((el) => el.getBoundingClientRect().width > 0).map(spanOf);
	}

	function scrollBy(direction: -1 | 1) {
		const v = view();
		if (!v) return;
		getAnimator()?.to(stepTarget(spans(), v, direction));
	}

	/** Brings `el` (an item or something inside one) fully into view. */
	function reveal(el: HTMLElement, animate: boolean) {
		if (!scroller) return;
		const item = [...scroller.children].find((child) => child.contains(el)) ?? el;
		const v = view();
		if (!v) return;
		const target = intoViewTarget(spanOf(item), { ...v, scroll: scroller.scrollLeft });
		if (target === null) return;
		if (animate) getAnimator()?.to(target);
		else scroller.scrollLeft = target;
		measure();
	}

	$effect(() => {
		if (!scroller) return;
		measure();
		// Faza 32: the arrows that `measure` shows or hides change the strip's
		// size; measuring inside the ResizeObserver callback looped ("ResizeObserver
		// loop completed with undelivered notifications"). Next frame instead.
		const later = frameThrottle(measure);
		const resize =
			typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(later.schedule);
		resize?.observe(scroller);
		const items =
			typeof MutationObserver === 'undefined' ? null : new MutationObserver(later.schedule);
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
		if (active) reveal(active, mounted);
		measure();
		// The first measurement may show the arrows. They take their place with
		// the next update of the page and make the strip narrower: look again.
		const width = scroller?.clientWidth;
		let alive = true;
		void tick().then(() => {
			if (alive && active?.isConnected && scroller && scroller.clientWidth !== width) reveal(active, false);
		});
		return () => (alive = false);
	});

	$effect(() => {
		const el = scroller;
		if (!el) return;
		const options = { passive: true };
		for (const name of ['wheel', 'touchstart', 'pointerdown'] as const)
			el.addEventListener(name, interrupt, options);
		return () => {
			for (const name of ['wheel', 'touchstart', 'pointerdown'] as const)
				el.removeEventListener(name, interrupt);
		};
	});

	onMount(() => {
		mounted = true;
		const remember = (event: KeyboardEvent) => {
			if (event.key === 'Tab' && scroller) beforeFocus = scroller.scrollLeft;
		};
		window.addEventListener('keydown', remember, true);
		return () => {
			window.removeEventListener('keydown', remember, true);
			animator?.stop();
		};
	});

	/** A tab reached with the keyboard: undo the browser's jump, then glide there. */
	function onfocusin(event: FocusEvent) {
		if (!scroller || !(event.target instanceof HTMLElement)) return;
		if (beforeFocus !== null && Math.abs(scroller.scrollLeft - beforeFocus) > 1)
			scroller.scrollLeft = beforeFocus;
		beforeFocus = null;
		reveal(event.target, true);
	}

	/** The user takes over: wheel, touch, a drag. */
	const interrupt = () => animator?.stop();

	const arrow =
		'scroll-tabs-arrow z-10 grid size-8 shrink-0 place-items-center self-center rounded-full text-neutral-300 transition-[opacity,color,background-color] duration-200 hover:bg-white/10 hover:text-gold focus-visible:bg-white/15 focus-visible:text-gold focus-visible:outline focus-visible:outline-2 focus-visible:outline-gold';
	const fits = $derived(atStart && atEnd);
</script>

<div class="flex min-w-0 items-stretch">
	{#if !fits}
		<button
			type="button"
			class="{arrow} {atStart ? 'pointer-events-none opacity-0' : 'opacity-100'}"
			aria-label={t('nav.scroll_left')}
			aria-hidden={atStart}
			tabindex={atStart ? -1 : 0}
			disabled={atStart}
			data-testid="scroll-left"
			onclick={() => scrollBy(-1)}
		>
			<Icon name="chevron_left" class="size-5" />
		</button>
	{/if}
	<div
		bind:this={scroller}
		onscroll={measure}
		{onfocusin}
		class="scroll-tabs flex min-w-0 flex-1 overflow-x-auto {className}"
		style:--tabs-left={atStart ? 1 : 0}
		style:--tabs-right={atEnd ? 1 : 0}
	>
		{@render children()}
	</div>
	{#if !fits}
		<button
			type="button"
			class="{arrow} {atEnd ? 'pointer-events-none opacity-0' : 'opacity-100'}"
			aria-label={t('nav.scroll_right')}
			aria-hidden={atEnd}
			tabindex={atEnd ? -1 : 0}
			disabled={atEnd}
			data-testid="scroll-right"
			onclick={() => scrollBy(1)}
		>
			<Icon name="chevron_right" class="size-5" />
		</button>
	{/if}
</div>

<style>
	/* No scrollbar anywhere; swipe and wheel still scroll. The edge fade
	   follows `--tabs-left` / `--tabs-right` (1: nothing more that way),
	   registered in layout.css so they fade instead of snapping. */
	.scroll-tabs {
		scrollbar-width: none;
		-ms-overflow-style: none;
		-webkit-overflow-scrolling: touch;
		overscroll-behavior-x: contain;
		--tabs-mask: linear-gradient(
			to right,
			rgb(0 0 0 / var(--tabs-left, 1)) 0,
			#000 2rem,
			#000 calc(100% - 2rem),
			rgb(0 0 0 / var(--tabs-right, 1)) 100%
		);
		-webkit-mask-image: var(--tabs-mask);
		mask-image: var(--tabs-mask);
		transition:
			--tabs-left 180ms ease,
			--tabs-right 180ms ease;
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
		.scroll-tabs,
		.scroll-tabs-arrow {
			transition: none;
		}
	}
</style>
