<!--
  Faza 47 — "Dostępna nowa wersja aplikacji. Odśwież".

  Mounted by `hooks.client.ts` straight into <body>, outside every layout,
  so it still shows over SvelteKit's bare error page.
  - A newer version on the server (SvelteKit's `updated`, which polls
    `/_app/version.json`): a small banner; nothing reloads by itself.
  - The server does not answer (an update is restarting it): "the page
    reloads by itself when it is back" (`staleState.mode = 'waiting'`).
  - Reloading did not help: what failed, "Odśwież" and the details.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { updated } from '$app/state';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { staleState } from './staleState.svelte';

	let dismissed = $state(false);
	let details = $state(false);

	const mode = $derived(staleState.mode ?? (updated.current && !dismissed ? 'update' : null));

	// Back to a tab left in the background: ask at once.
	onMount(() => {
		const visible = () => {
			if (document.visibilityState === 'visible') void updated.check();
		};
		document.addEventListener('visibilitychange', visible);
		return () => document.removeEventListener('visibilitychange', visible);
	});

	function refresh() {
		location.assign(staleState.target || location.href);
	}
</script>

{#if mode}
	<div
		class="update-banner fixed inset-x-0 top-20 z-[80] mx-auto flex w-fit max-w-[calc(100%-2rem)] flex-wrap items-center gap-x-3 gap-y-2 rounded-lg border px-4 py-3 shadow-2xl backdrop-blur {mode ===
		'failed'
			? 'border-red-500/40 bg-neutral-950/95'
			: 'border-gold/40 bg-neutral-950/95'}"
		role={mode === 'failed' ? 'alert' : 'status'}
		aria-live="polite"
		data-testid="update-banner"
		data-mode={mode}
	>
		<Icon
			name="refresh"
			class="size-5 shrink-0 text-gold {mode === 'waiting' ? 'animate-spin motion-reduce:animate-none' : ''}"
		/>
		<p class="min-w-0 text-sm text-neutral-100">
			{mode === 'waiting'
				? t('app_update.waiting')
				: mode === 'failed'
					? t('app_update.failed')
					: t('app_update.available')}
		</p>
		{#if mode !== 'waiting'}
			<button
				type="button"
				class="rounded-md bg-gold px-3 py-1.5 text-sm font-medium text-black focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
				onclick={refresh}
				data-testid="update-refresh"
			>
				{t('app_update.refresh')}
			</button>
		{/if}
		{#if mode === 'update' && !staleState.mode}
			<button
				type="button"
				class="rounded-md px-3 py-1.5 text-sm text-neutral-300 ring-1 ring-white/15 hover:text-white"
				onclick={() => (dismissed = true)}
			>
				{t('app_update.later')}
			</button>
		{/if}
		{#if mode === 'failed' && staleState.detail}
			<button
				type="button"
				class="text-xs text-neutral-400 underline hover:text-gold"
				aria-expanded={details}
				onclick={() => (details = !details)}
			>
				{t('app_update.details')}
			</button>
			{#if details}
				<p class="w-full font-mono text-xs break-all text-neutral-400">{staleState.detail}</p>
			{/if}
		{/if}
	</div>
{/if}

<style>
	.update-banner {
		animation: update-in 200ms ease-out;
	}
	@keyframes update-in {
		from {
			opacity: 0;
			transform: translateY(-0.5rem);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.update-banner {
			animation-duration: 1ms;
		}
	}
</style>
