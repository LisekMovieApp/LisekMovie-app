<!--
  Faza 42 — one section of the games page could not load: what happened,
  the error code, "try again" for this section only, and the details an
  administrator needs to find the request in the server's log.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import type { SectionFailure } from './hub';

	let {
		message,
		failure,
		onretry,
		testid
	}: { message: string; failure: SectionFailure; onretry: () => void; testid?: string } = $props();

	let copied = $state(false);

	async function copy() {
		try {
			await navigator.clipboard.writeText(failure.details);
			copied = true;
		} catch {
			copied = false;
		}
	}
</script>

<div
	class="mt-4 rounded-xl border border-amber-500/30 bg-amber-500/10 p-4 text-sm"
	role="alert"
	data-testid={testid}
>
	<p class="flex items-start gap-2 text-neutral-200">
		<Icon name="alert" class="mt-0.5 size-4 shrink-0 text-amber-400" />{message}
	</p>
	<p class="mt-1 text-xs text-neutral-400">{t('games.error_code', { code: failure.code })}</p>
	<div class="mt-3 flex flex-wrap gap-2">
		<button
			type="button"
			class="inline-flex items-center gap-1.5 rounded-lg bg-gold px-3 py-1.5 font-semibold text-black hover:brightness-110"
			onclick={onretry}
		>
			<Icon name="refresh" class="size-4" />{t('games.retry')}
		</button>
		<button
			type="button"
			class="inline-flex items-center gap-1.5 rounded-lg border border-white/15 px-3 py-1.5 text-neutral-200 hover:border-gold/50"
			onclick={copy}
		>
			<Icon name="copy" class="size-4" />{copied
				? t('games.details_copied')
				: t('games.copy_details')}
		</button>
	</div>
</div>
