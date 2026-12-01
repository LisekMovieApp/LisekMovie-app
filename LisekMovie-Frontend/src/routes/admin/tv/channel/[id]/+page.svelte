<!--
  Faza 30 — the old schedule page now opens the channel studio on its
  "Ramówki" section (old links and bookmarks keep working).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';

	onMount(() => {
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolve() plus the section anchor
		void goto(`${resolve('/admin/tv/channels/[id]', { id: page.params.id ?? '' })}#schedules`, { replaceState: true });
	});
</script>
