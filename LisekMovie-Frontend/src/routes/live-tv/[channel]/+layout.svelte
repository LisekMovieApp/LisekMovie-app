<!--
  Faza 32 — the live TV player inside an error boundary: when it fails, the
  fallback with "Spróbuj ponownie" shows and the rest of the app (and the
  router) keeps working.
-->
<script lang="ts">
	import ErrorFallback from '$lib/navigation/ErrorFallback.svelte';
	import { reportBoundaryError } from '$lib/logs/clientLog';

	let { children } = $props();
</script>

<svelte:boundary onerror={(error) => reportBoundaryError(error, 'live TV')}>
	{@render children()}
	{#snippet failed(_error, reset)}<div class="fixed inset-0 z-[60]"><ErrorFallback {reset} dark /></div>{/snippet}
</svelte:boundary>
