<!--
  Faza 35 — a breakdown as horizontal bars (platforms, codecs, genres…),
  each with its label, value and share. With `onselect` a row is a
  button (e.g. "filter by this").
-->
<script lang="ts" module>
	import type { IconName } from '$lib/components/Icon.svelte';

	export interface BarItem {
		key: string;
		label: string;
		value: number;
		/** The value as shown ("12 godz. 40 min"). */
		display: string;
		/** Extra line under the label. */
		sub?: string;
		color?: string;
		icon?: IconName;
	}
</script>

<script lang="ts">
	import Icon from '$lib/components/Icon.svelte';
	import { formatPercent } from './format';

	let {
		items,
		onselect,
		max = 10,
		share = true,
		label
	}: {
		items: BarItem[];
		onselect?: (key: string) => void;
		/** Rows shown. */
		max?: number;
		/** Show each row's share of the total (off for ratios). */
		share?: boolean;
		/** Names the list for screen readers. */
		label: string;
	} = $props();

	const top = $derived(items.slice(0, max));
	const sum = $derived(items.reduce((a, b) => a + Math.max(0, b.value), 0));
	const biggest = $derived(Math.max(1, ...top.map((i) => i.value)));
</script>

<ul class="flex flex-col gap-2.5" aria-label={label}>
	{#each top as item (item.key)}
		<li>
			{#snippet row()}
				<span class="flex items-baseline justify-between gap-2 text-sm">
					<span
						class="flex min-w-0 items-center gap-1.5 truncate {onselect
							? 'group-hover:text-gold'
							: ''}"
					>
						{#if item.icon}<Icon name={item.icon} class="size-3.5 shrink-0" />{/if}
						<span class="truncate">{item.label}</span>
					</span>
					<span class="shrink-0 text-xs text-neutral-400 tabular-nums"
						>{item.display}{share
							? ` · ${formatPercent(sum > 0 ? item.value / sum : 0)}`
							: ''}</span
					>
				</span>
				{#if item.sub}<span class="block truncate text-xs text-neutral-500">{item.sub}</span>{/if}
				<span class="mt-1 block h-1.5 overflow-hidden rounded-full bg-white/10">
					<span
						class="bar-fill block h-full rounded-full"
						style:width="{(Math.max(0, item.value) / biggest) * 100}%"
						style:background={item.color ?? '#bda24d'}
					></span>
				</span>
			{/snippet}
			{#if onselect}
				<button
					type="button"
					class="group w-full text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-gold"
					onclick={() => onselect(item.key)}
				>
					{@render row()}
				</button>
			{:else}
				<div>{@render row()}</div>
			{/if}
		</li>
	{/each}
</ul>

<style>
	.bar-fill {
		transition: width 400ms ease-out;
	}
	@media (prefers-reduced-motion: reduce) {
		.bar-fill {
			transition: none;
		}
	}
</style>
