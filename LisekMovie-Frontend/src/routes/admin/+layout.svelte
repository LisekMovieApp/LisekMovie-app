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
	import { fetchFilesBadge } from '$lib/files/api';
	import TabLabel from '$lib/components/TabLabel.svelte';
	import { ADMIN_TABS, badgesOf } from '$lib/admin/tabs';

	let { children } = $props();

	// Faza 14: the tab strip scrolls without a visible scrollbar; Faza 29:
	// arrow buttons and the edge fade come from `ScrollTabs`.

	// Faza 44: the tabs (address, label, icon, counters) live in one list.
	const tabs = ADMIN_TABS;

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
		// Faza 46: missing files and unavailable folders (Ostrzeżenia).
		fetchFilesBadge(token)
			.then((b) => (fileIssues = b.missing + b.alerts))
			.catch(() => {});
	});
	let newErrors = $state(0);
	let fileIssues = $state(0);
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
					{@const badges = badgesOf(tab)}
					<!-- Faza 44: on phones the other tabs show their icon only (label as tooltip and for screen readers). -->
					<a
						href={resolve(tab.href)}
						aria-current={active ? 'page' : undefined}
						title={active ? undefined : t(tab.labelKey)}
						data-icon={tab.icon}
						class="flex items-center border-b-2 px-3 py-3 text-sm font-medium whitespace-nowrap transition-colors {active
							? 'border-gold text-gold'
							: 'border-transparent text-neutral-400 hover:text-neutral-200'}"
					>
						<TabLabel icon={tab.icon} label={t(tab.labelKey)} compact={!active}>
							{#if badges.includes('errors') && newErrors > 0}
								<span class="rounded-full bg-red-500 px-1.5 text-xs font-semibold text-white" data-testid="errors-badge">{newErrors}</span>
							{/if}
							{#if badges.includes('files') && fileIssues > 0}
								<span class="rounded-full bg-amber-500 px-1.5 text-xs font-semibold text-black" data-testid="files-badge">{fileIssues}</span>
							{/if}
							{#if badges.includes('reports') && newReports > 0}
								<span class="rounded-full bg-gold px-1.5 text-xs font-semibold text-black">{newReports}</span>
							{/if}
						</TabLabel>
					</a>
				{/each}
			</ScrollTabs>
		</div>
	</nav>

	{@render children()}
</div>
