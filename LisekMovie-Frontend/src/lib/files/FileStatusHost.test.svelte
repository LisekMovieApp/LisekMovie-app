<!-- Test host: like the detail page, it lets go of its item. -->
<script lang="ts">
	import FileStatusBar from './FileStatusBar.svelte';
	let { item }: { item: { id: string } | null } = $props();
	let missing = $state(false);
</script>

{#if item}<FileStatusBar itemId={item.id} token="t" bind:missing />{/if}
