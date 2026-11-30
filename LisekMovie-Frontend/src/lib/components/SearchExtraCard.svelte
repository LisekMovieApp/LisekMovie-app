<!--
  Faza 28 — a search hit from a music, audiobook or e-book library: a
  cover (square or book-shaped), a title and a line under it. A track
  plays on click; everything else opens its page.
-->
<script lang="ts">
	import Icon, { type IconName } from './Icon.svelte';

	let {
		href = null,
		onclick = null,
		cover = null,
		title,
		subtitle = '',
		shape = 'square',
		icon = 'music'
	}: { href?: string | null; onclick?: (() => void) | null; cover?: string | null; title: string; subtitle?: string; shape?: 'square' | 'round' | 'book'; icon?: IconName } = $props();

	let broken = $state(false);
	const frame = $derived(shape === 'book' ? 'aspect-[2/3] rounded-md' : shape === 'round' ? 'aspect-square rounded-full' : 'aspect-square rounded-md');
</script>

{#snippet body()}
	<div class="{frame} w-full overflow-hidden bg-surface">
		{#if cover && !broken}
			<img src={cover} alt="" loading="lazy" class="size-full object-cover" onerror={() => (broken = true)} />
		{:else}
			<div class="grid size-full place-items-center text-neutral-600"><Icon name={icon} class="size-8" /></div>
		{/if}
	</div>
	<span class="mt-2 block truncate text-sm text-neutral-100 group-hover:text-gold">{title}</span>
	{#if subtitle}<span class="block truncate text-xs text-neutral-400">{subtitle}</span>{/if}
{/snippet}

<div class="w-32 shrink-0 md:w-36">
	{#if href}
		<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- the caller passes a resolved path -->
		<a {href} class="group block text-left">{@render body()}</a>
	{:else}
		<button type="button" class="group block w-full text-left" onclick={() => onclick?.()}>{@render body()}</button>
	{/if}
</div>
