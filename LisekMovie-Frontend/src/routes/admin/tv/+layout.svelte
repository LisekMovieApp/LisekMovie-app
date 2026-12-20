<!--
  Faza 26 — the "Telewizja" admin area: own channels, ads and bumpers,
  IPTV channels and the programme guide. A second tab strip under the
  admin one.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import ScrollTabs from '$lib/components/ScrollTabs.svelte';
	import TabLabel from '$lib/components/TabLabel.svelte';
	import { TV_TABS } from '$lib/admin/tabs';

	let { children } = $props();

	// Faza 44: icons and labels in `$lib/admin/tabs`.
	const tabs = TV_TABS;

	function isActive(href: string): boolean {
		const path = page.url.pathname;
		if (href === '/admin/tv') {
			return path === href || path.startsWith('/admin/tv/channel');
		}
		return path.startsWith(href);
	}
</script>

<!-- Faza 44: the same strip as the admin bar (ScrollTabs: arrows, fade), pills as before, with icons. -->
<nav class="mx-auto mt-6 max-w-5xl px-4 md:px-8" aria-label={t('tv_admin.nav')}>
	<ScrollTabs class="gap-2 py-0.5" current={page.url.pathname}>
		{#each tabs as tab (tab.href)}
			<a
				href={resolve(tab.href)}
				aria-current={isActive(tab.href) ? 'page' : undefined}
				data-icon={tab.icon}
				class="flex shrink-0 items-center rounded-full px-4 py-1.5 text-sm whitespace-nowrap transition-colors {isActive(tab.href)
					? 'bg-gold text-black'
					: 'bg-white/5 text-neutral-300 hover:bg-white/10'}"
			>
				<TabLabel icon={tab.icon} label={t(tab.labelKey)} />
			</a>
		{/each}
	</ScrollTabs>
</nav>

{@render children()}
