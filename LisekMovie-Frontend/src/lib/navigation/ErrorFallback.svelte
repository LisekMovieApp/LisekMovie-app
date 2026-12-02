<!--
  Faza 32 — what a reader or a player shows instead of itself when it
  failed (inside a <svelte:boundary>): the rest of the app keeps working.
-->
<script lang="ts">
	import { t } from '$lib/i18n';

	let { reset, dark = false }: { reset: () => void; dark?: boolean } = $props();
</script>

<div class="grid size-full min-h-48 place-items-center p-6 text-center {dark ? 'bg-black text-white' : ''}" role="alert" data-testid="error-fallback">
	<div>
		<p class="text-base text-neutral-100">{t('common.something_wrong')}</p>
		<button type="button" class="mt-4 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black" onclick={reset}>{t('common.retry')}</button>
	</div>
</div>
