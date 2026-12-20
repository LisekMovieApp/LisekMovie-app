<!--
  Faza 43 — one tile of the main panel: a title with an icon, its own
  states (a skeleton while loading, an error with "Spróbuj ponownie"),
  and a button that folds it (remembered per administrator by the page).
  A tile that fails never takes the others down.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon, { type IconName } from '$lib/components/Icon.svelte';

	let {
		id,
		title,
		icon,
		loading = false,
		error = null,
		collapsed = false,
		ontoggle,
		onretry,
		badge = null,
		class: className = '',
		actions,
		children
	}: {
		id: string;
		title: string;
		icon: IconName;
		loading?: boolean;
		/** An i18n key, or null. */
		error?: string | null;
		collapsed?: boolean;
		ontoggle?: (id: string) => void;
		onretry?: () => void;
		/** A short number or word next to the title. */
		badge?: string | null;
		class?: string;
		actions?: Snippet;
		children?: Snippet;
	} = $props();
</script>

<section
	class="dash-tile flex min-w-0 flex-col rounded-2xl bg-white/[0.04] p-4 ring-1 ring-white/10 md:p-5 {className}"
	aria-busy={loading}
	data-tile={id}
>
	<header
		class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1"
		class:mb-3={!collapsed}
	>
		<h2 class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 font-semibold text-neutral-100">
			<Icon name={icon} class="size-5 shrink-0 text-gold" />
			<span class="truncate">{title}</span>
			{#if badge}
				<span class="rounded-full bg-gold/15 px-2 py-0.5 text-xs font-semibold text-gold"
					>{badge}</span
				>
			{/if}
		</h2>
		<div class="flex shrink-0 items-center gap-1">
			{#if !collapsed}{@render actions?.()}{/if}
			{#if ontoggle}
				<button
					type="button"
					class="grid size-8 place-items-center rounded-md text-neutral-400 hover:bg-white/10 hover:text-gold focus-visible:outline-2 focus-visible:outline-gold"
					aria-expanded={!collapsed}
					aria-label={collapsed
						? t('dashboard.expand', { title })
						: t('dashboard.collapse', { title })}
					onclick={() => ontoggle(id)}
				>
					<Icon name={collapsed ? 'chevron_down' : 'chevron_up'} class="size-4" />
				</button>
			{/if}
		</div>
	</header>
	{#if !collapsed}
		<div class="min-w-0 flex-1">
			{#if error}
				<div role="alert" class="flex flex-col items-start gap-3 py-4 text-sm">
					<p class="flex items-center gap-2 text-red-300">
						<Icon name="alert" class="size-4" />{t(error)}
					</p>
					{#if onretry}
						<button
							type="button"
							class="inline-flex items-center gap-1.5 rounded-md border border-white/15 px-3 py-1.5 text-neutral-200 hover:border-gold focus-visible:outline-2 focus-visible:outline-gold"
							onclick={onretry}
						>
							<Icon name="refresh" class="size-4" />{t('dashboard.retry')}
						</button>
					{/if}
				</div>
			{:else if loading}
				<div class="space-y-3 py-1" role="status" aria-label={t('dashboard.loading')}>
					{#each [0, 1, 2] as i (i)}
						<div class="flex items-center gap-3">
							<div class="skeleton size-9 rounded-lg"></div>
							<div class="skeleton h-3 flex-1 rounded"></div>
						</div>
					{/each}
				</div>
			{:else}
				{@render children?.()}
			{/if}
		</div>
	{/if}
</section>

<style>
	.skeleton {
		background: rgba(255, 255, 255, 0.08);
		animation: pulse 1.6s ease-in-out infinite;
	}
	@keyframes pulse {
		50% {
			opacity: 0.45;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.skeleton {
			animation: none;
		}
	}
</style>
