<!--
  Faza 53 — where the Desktop, Android and iOS apps send an administrator:
  `/open-panel#<ticket>`. Trades the ticket for a session and goes on to
  the panel; an administrator who is signed in here already just goes on.
  The ticket leaves the address before anything else happens.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { t } from '$lib/i18n';
	import { markInApp, ticketIn, useTicket, type Outcome } from '$lib/panel/ticket';
	import logoText from '$lib/assets/logo_text.svg';

	let problem = $state<Exclude<Outcome, 'ok'> | null>(null);

	onMount(async () => {
		const ticket = ticketIn(location.hash);
		const embedded = page.url.searchParams.get('app') === '1';
		if (embedded) markInApp();
		// Not SvelteKit's: its router starts after this page is mounted.
		history.replaceState(history.state, '', location.pathname + location.search);
		// Inside an app the session must be the app's own, whatever is left here.
		if (embedded || !page.data.user?.is_admin) {
			const outcome = ticket ? await useTicket(ticket, embedded) : 'expired';
			if (outcome !== 'ok') {
				problem = outcome;
				return;
			}
		}
		await goto(resolve('/admin'), { replaceState: true, invalidateAll: true });
	});
</script>

<svelte:head><title>{t('open_panel.title')}</title></svelte:head>

<main class="flex min-h-screen flex-col items-center justify-center gap-6 bg-base px-6 py-12 text-center">
	<img src={logoText} alt="LisekMovie" class="w-40" />
	{#if problem}
		<div class="max-w-sm space-y-4" role="alert" data-testid="open-panel-problem">
			<p class="text-sm text-neutral-200">{t(`open_panel.${problem}`)}</p>
			<a class="inline-block rounded-md bg-gold px-4 py-2.5 font-medium text-black hover:bg-gold-dim" href={resolve('/login')}>{t('auth.sign_in')}</a>
		</div>
	{:else}
		<p class="text-sm text-neutral-400" role="status">{t('open_panel.opening')}</p>
	{/if}
</main>
