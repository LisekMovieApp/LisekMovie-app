<!--
  Shared chrome for everything under /admin/**: a small tab bar so an admin
  can move between "Wtyczki" (providers) and "Biblioteki" (libraries)
  without going back through the account menu each time. The actual
  admin-only guard lives in this route's `+layout.ts` (data this component
  never needs directly — SvelteKit runs it regardless of whether the
  `.svelte` sibling reads its `data`), so this file is presentation only.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import ScrollTabs from '$lib/components/ScrollTabs.svelte';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { countReports } from '$lib/admin/reports';
	import { fetchErrorBadge } from '$lib/admin/dashboard/api';
	import Icon from '$lib/components/Icon.svelte';

	let { children } = $props();

	// Faza 14: the tab strip scrolls without a visible scrollbar; Faza 29:
	// arrow buttons and the edge fade come from `ScrollTabs`.

	const tabs = [
		// Faza 43: the main panel first; /admin opens it.
		{ href: '/admin/dashboard', labelKey: 'dashboard.tab' },
        { href: '/admin/users', labelKey: 'admin.tab_users' },
		{ href: '/admin/plugins', labelKey: 'admin.tab_plugins' },
		{ href: '/admin/stats', labelKey: 'player.stats' },
		{ href: '/admin/api', labelKey: 'admin.tab_api' },
		{ href: '/admin/clients', labelKey: 'clients_admin.tab' },
        { href: '/admin/playback', labelKey: 'admin.tab_hardware' },
		{ href: '/admin/trickplay', labelKey: 'trickplay_admin.tab' },
        { href: '/admin/notifications', labelKey: 'notifications.title' },
		{ href: '/admin/tv', labelKey: 'tv_admin.tab' },
		{ href: '/admin/games', labelKey: 'nav.games' },
		{ href: '/admin/libraries', labelKey: 'admin.tab_libraries' },
		{ href: '/admin/media/fallback', labelKey: 'admin.tab_fallback' },
		{ href: '/admin/reports', labelKey: 'reports_admin.tab' },
		{ href: '/admin/logs', labelKey: 'logs.tab' }
	] as const;

	// Faza 42: unread problem reports, next to the "Zgłoszenia" tab; read
	// again when the admin moves between tabs.
	let newReports = $state(0);
	$effect(() => {
		void page.url.pathname;
		const token = getSessionCookieClientSide();
		if (!token) return;
		countReports(token, 'new')
			.then((count) => (newReports = count))
			.catch(() => {});
		// Faza 43: new errors since the admin marked them read (panel and logs tabs).
		fetchErrorBadge(token)
			.then((b) => (newErrors = b.new_errors))
			.catch(() => {});
	});
	let newErrors = $state(0);
</script>

<!--
  `pt-24` clears the fixed Navbar (up to ~88px tall unscrolled: h-16 logo +
  py-3) — without it this tab bar sits directly underneath the navbar's own
  interactive area and swallows clicks meant for these links, since it's
  the very first thing on the page with nothing above it to push it down
  (every other page's first interactive content is further down, past its
  own heading, and never hit this).
-->
<div class="pt-24">
	<nav class="border-b border-white/10 bg-surface/40 px-4 md:px-8">
		<div class="mx-auto max-w-5xl">
			<ScrollTabs class="admin-tabs gap-1" current={page.url.pathname}>
				{#each tabs as tab (tab.href)}
					{@const active = page.url.pathname.startsWith(tab.href)}
					<a
						href={resolve(tab.href)}
						aria-current={active ? 'page' : undefined}
						class="border-b-2 px-3 py-3 text-sm font-medium whitespace-nowrap transition-colors {active
							? 'border-gold text-gold'
							: 'border-transparent text-neutral-400 hover:text-neutral-200'}"
					>
						{#if tab.href === '/admin/dashboard'}<Icon name="dashboard" class="mr-1 inline size-4 align-[-3px]" />{/if}{t(tab.labelKey)}
						{#if (tab.href === '/admin/dashboard' || tab.href === '/admin/logs') && newErrors > 0}
							<span class="ml-1 rounded-full bg-red-500 px-1.5 text-xs font-semibold text-white" data-testid="errors-badge">{newErrors}</span>
						{/if}
						{#if tab.href === '/admin/reports' && newReports > 0}
							<span class="ml-1 rounded-full bg-gold px-1.5 text-xs font-semibold text-black">{newReports}</span>
						{/if}
					</a>
				{/each}
			</ScrollTabs>
		</div>
	</nav>

	{@render children()}
</div>
