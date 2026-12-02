<!--
  Faza 32 — test-only: stands in for SvelteKit swapping the old page for the
  new one. `show` picks which of two components is mounted; switching
  tears the first down and mounts the second in the same flush, as a
  client-side navigation does.
-->
<script lang="ts">
	import type { Component } from 'svelte';

	let {
		show,
		from,
		to,
		fromProps = {},
		toProps = {}
	}: {
		show: 'from' | 'to';
		from: Component<Record<string, unknown>>;
		to: Component<Record<string, unknown>>;
		fromProps?: Record<string, unknown>;
		toProps?: Record<string, unknown>;
	} = $props();

	const From = $derived(from);
	const To = $derived(to);
</script>

{#if show === 'from'}
	<From {...fromProps} />
{:else}
	<To {...toProps} />
{/if}
