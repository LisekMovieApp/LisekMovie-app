<!--
  Faza 33 — test-only: a reader that reports an error code as soon as it
  mounts, as a reader does when the file cannot be read.
-->
<script lang="ts">
	import { onMount } from 'svelte';

	let { onerror }: { onerror: (code: string) => void } = $props();
	onMount(() => onerror('bad_book'));
</script>
