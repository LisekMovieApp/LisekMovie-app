<!--
  Faza 28 — a library's name with its optional subtitle under it ("Filmy" /
  "Anime"). The subtitle is small and muted, with a faint accent; with no
  subtitle nothing is rendered and the layout stays as it was.
-->
<script lang="ts">
	let {
		name,
		subtitle = null,
		size = 'page'
	}: { name: string; subtitle?: string | null; size?: 'page' | 'nav' | 'card' } = $props();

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
{:else}
	<span class="flex min-w-0 flex-col">
		<span class="truncate">{name}</span>
		{#if text}
			<span class="truncate text-xs font-normal text-gold/60" data-testid="library-subtitle">{text}</span>
		{/if}
	</span>
{/if}
