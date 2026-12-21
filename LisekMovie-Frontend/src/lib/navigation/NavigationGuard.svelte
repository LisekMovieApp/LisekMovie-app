<!--
  Faza 32 — watches client-side navigations (see `watchdog.ts`). When one
  does not finish (an error while the old page was torn down, or no new
  page for 15 s) it says so and offers to open the address again with a
  full page load, which is what F5 did for the user.
-->
<script lang="ts">
	import { afterNavigate, beforeNavigate, onNavigate } from '$app/navigation';
	import { t } from '$lib/i18n';
	import { NavigationWatchdog } from './watchdog';
	import { notePendingNavigation } from '$lib/app/staleClient';

	const dog = new NavigationWatchdog();
	let stuck = $state<string | null>(null);
	let timer: ReturnType<typeof setInterval> | undefined;

	function watch() {
		clearInterval(timer);
		timer = setInterval(() => {
			const at = dog.check(Date.now(), location.href);
			if (at) {
				stuck = at;
				clearInterval(timer);
			} else if (!dog.pending) clearInterval(timer);
		}, 500);
	}

	beforeNavigate((nav) => {
		// A full reload or a link out of the app needs no watching.
		if (nav.willUnload || !nav.to) return;
		// Another handler (unsaved changes) may still cancel it; then the
		// address never changes and the watchdog stays quiet.
		dog.begin(nav.to.url.href, Date.now());
		// Faza 47: a failed load of this page reloads this address.
		notePendingNavigation(nav.to.url.href);
		watch();
	});
	onNavigate(() => dog.commit());
	afterNavigate(() => {
		notePendingNavigation(null);
		dog.complete();
		stuck = null;
		clearInterval(timer);
	});

	$effect(() => {
		const onError = () => dog.error(Date.now());
		window.addEventListener('error', onError);
		window.addEventListener('unhandledrejection', onError);
		return () => {
			window.removeEventListener('error', onError);
			window.removeEventListener('unhandledrejection', onError);
			clearInterval(timer);
		};
	});

	function retry() {
		const target = stuck;
		stuck = null;
		dog.dismiss();
		if (target) location.assign(target);
	}
</script>

{#if stuck}
	<div class="fixed inset-x-0 top-20 z-[70] mx-auto w-fit max-w-[calc(100%-2rem)] rounded-lg border border-red-500/40 bg-base/95 px-5 py-4 shadow-2xl" role="alert" data-testid="navigation-stuck">
		<p class="text-sm text-neutral-100">{t('common.navigation_stuck')}</p>
		<div class="mt-3 flex gap-2">
			<button type="button" class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black" onclick={retry}>{t('common.retry')}</button>
			<button type="button" class="rounded-md px-4 py-2 text-sm text-neutral-300 ring-1 ring-white/15" onclick={() => ((stuck = null), dog.dismiss())}>{t('common.close')}</button>
		</div>
	</div>
{/if}
