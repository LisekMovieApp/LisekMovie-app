<!--
  Faza 31 — what a list shows when its data did not come: the reason
  (no answer in time, or another error) and "Spróbuj ponownie", instead of
  a skeleton that never ends.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { listErrorKey } from '$lib/net/timeout';

	let { error, onretry, message = null }: { error: unknown; onretry: () => void; message?: string | null } = $props();
	const timeout = $derived(listErrorKey(error) === 'common.request_timeout');
</script>

<div class="flex flex-col items-start gap-3" role="alert" data-testid="list-error">
	<p class="text-sm text-red-400">{timeout ? t('common.request_timeout') : (message ?? t('common.load_failed'))}</p>
	<button type="button" class="rounded-md border border-neutral-700 px-4 py-2 text-sm text-neutral-200 transition-colors hover:border-gold-dim" onclick={onretry}>{t('common.retry')}</button>
</div>
