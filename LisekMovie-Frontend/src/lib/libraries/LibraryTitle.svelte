<!--
  Faza 28 — a library's name with its optional subtitle under it ("Filmy" /
  "Anime"). The subtitle is small and muted, with a faint accent; with no
  subtitle nothing is rendered and the layout stays as it was. `inline`
  (Faza 29) keeps both on one line for the low top navigation bar.
-->
<script lang="ts">
	let {
		name,
		subtitle = null,
		size = 'page'
	}: { name: string; subtitle?: string | null; size?: 'page' | 'nav' | 'card' | 'inline' } = $props();

	const text = $derived((subtitle ?? '').trim());
</script>

{#if size === 'page'}
	<div class="min-w-0">
		<h1 class="truncate text-2xl font-semibold text-neutral-100">{name}</h1>
		{#if text}
			<p class="mt-1 truncate text-sm text-neutral-400" data-testid="library-subtitle">
				<span class="mr-2 inline-block h-3 w-0.5 rounded-full bg-gold/50 align-[-1px]" aria-hidden="true"></span>{text}
			</p>
		{/if}
	</div>
{:else if size === 'inline'}
	<!-- Faza 29: one line for the top bar — the name, then a small muted subtitle. -->
	<span class="inline-flex min-w-0 items-baseline gap-1.5">
		<span>{name}</span>
		{#if text}
			<span class="max-w-[9rem] truncate text-[0.7rem] font-normal tracking-wide text-gold/70" data-testid="library-subtitle">{text}</span>
		{/if}
	</span>
{:else}
	<span class="flex min-w-0 flex-col">
		<span class="truncate">{name}</span>
		{#if text}
			<span class="truncate text-xs font-normal text-gold/60" data-testid="library-subtitle">{text}</span>
		{/if}
	</span>
{/if}
