<!--
  Faza 35 — a card of the statistics page with its states: a skeleton
  while loading, an error with "Try again", an empty message, the
  content. `exportable` adds "Save as PNG" for the chart inside (its
  first `<svg>`).
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { svgToPng } from './png';

	let {
		title,
		subtitle = '',
		loading = false,
		error = null,
		empty = false,
		emptyText = '',
		onretry,
		exportable = false,
		class: className = '',
		skeleton = 'chart',
		actions,
		children
	}: {
		title: string;
		subtitle?: string;
		loading?: boolean;
		/** An i18n key or null. */
		error?: string | null;
		empty?: boolean;
		emptyText?: string;
		onretry?: () => void;
		exportable?: boolean;
		class?: string;
		skeleton?: 'chart' | 'list' | 'tiles';
		actions?: Snippet;
		children?: Snippet;
	} = $props();

	let body = $state<HTMLElement>();
	let exporting = $state(false);

	async function exportPng() {
		const svg = body?.querySelector('svg[data-chart]');
		if (!(svg instanceof SVGSVGElement)) return;
		exporting = true;
		try {
			await svgToPng(svg, title);
		} finally {
			exporting = false;
		}
	}
</script>

<section
	class="stats-card flex min-w-0 flex-col rounded-xl bg-white/[0.04] p-4 ring-1 ring-white/10 md:p-5 {className}"
	aria-busy={loading}
>
	<header class="mb-3 flex items-start justify-between gap-3">
		<div class="min-w-0">
			<h2 class="font-semibold text-neutral-100">{title}</h2>
			{#if subtitle}<p class="mt-0.5 text-xs text-neutral-400">{subtitle}</p>{/if}
		</div>
		<div class="no-print flex shrink-0 items-center gap-1">
			{@render actions?.()}
			{#if exportable && !loading && !error && !empty}
				<button
					type="button"
					class="grid size-8 place-items-center rounded-md text-neutral-400 hover:bg-white/10 hover:text-gold focus-visible:outline-2 focus-visible:outline-gold disabled:opacity-50"
					title={t('analytics.export_png')}
					aria-label={t('analytics.export_png_of', { title })}
					disabled={exporting}
					onclick={exportPng}
				>
					<Icon name="download" class="size-4" />
				</button>
			{/if}
		</div>
	</header>
	<div bind:this={body} class="min-w-0 flex-1">
		{#if error}
			<div role="alert" class="flex flex-col items-start gap-3 py-6 text-sm">
				<p class="text-red-300">{t(error)}</p>
				{#if onretry}
					<button
						type="button"
						class="rounded-md border border-white/15 px-3 py-1.5 text-neutral-200 hover:border-gold focus-visible:outline-2 focus-visible:outline-gold"
						onclick={onretry}
					>
						{t('analytics.retry')}
					</button>
				{/if}
			</div>
		{:else if loading}
			<div
				class="animate-pulse motion-reduce:animate-none"
				role="status"
				aria-label={t('analytics.loading')}
			>
				{#if skeleton === 'list'}
					{#each [0, 1, 2, 3, 4] as i (i)}
						<div class="mb-3 flex items-center gap-3">
							<div class="size-9 rounded bg-white/10"></div>
							<div class="h-3 flex-1 rounded bg-white/10"></div>
						</div>
					{/each}
				{:else if skeleton === 'tiles'}
					<div class="h-10 w-1/2 rounded bg-white/10"></div>
					<div class="mt-3 h-6 rounded bg-white/5"></div>
				{:else}
					<div class="flex h-44 items-end gap-1">
						{#each [40, 65, 30, 80, 55, 70, 45, 90, 60, 35, 75, 50] as h, i (i)}
							<div class="flex-1 rounded-t bg-white/10" style:height="{h}%"></div>
						{/each}
					</div>
				{/if}
			</div>
		{:else if empty}
			<p class="py-8 text-center text-sm text-neutral-400">{emptyText || t('analytics.empty')}</p>
		{:else}
			{@render children?.()}
		{/if}
	</div>
</section>
