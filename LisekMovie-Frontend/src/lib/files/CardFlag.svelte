<!--
  Faza 46 — the chip on a card: "Niedostępne" (the file is missing) or
  "Zreuploadowano" (a better file replaced it). Top right, below the
  card's own top-left badge.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { ensureFileFlags, flagOf } from './flags.svelte';

	let { id }: { id: string } = $props();
	onMount(() => void ensureFileFlags());
	const flag = $derived(flagOf(id));
</script>

{#if flag}
	<span
		class="pointer-events-none absolute top-1.5 right-1.5 z-[1] flex items-center gap-1 rounded px-1.5 py-0.5 text-[0.6rem] font-semibold ring-1 backdrop-blur sm:text-xs {flag ===
		'missing'
			? 'bg-black/75 text-amber-200 ring-amber-400/50'
			: 'bg-black/75 text-emerald-200 ring-emerald-400/50'}"
		data-flag={flag}
	>
		<Icon name={flag === 'missing' ? 'file_x' : 'upload'} class="size-3 sm:size-3.5" />
		{flag === 'missing' ? t('files.chip.missing') : t('files.chip.reuploaded')}
	</span>
{/if}
