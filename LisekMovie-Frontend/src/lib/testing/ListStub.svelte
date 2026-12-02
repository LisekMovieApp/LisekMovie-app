<!--
  Faza 32 — test-only: a "library list" page that loads on mount, so a test
  can see that the navigation after leaving another page completed.
-->
<script lang="ts">
	import { onMount } from 'svelte';

	let { onload }: { onload: () => void } = $props();
	onMount(() => onload());
</script>

<p data-testid="list-page"></p>
