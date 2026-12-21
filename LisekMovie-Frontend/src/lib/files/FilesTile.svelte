<!--
  Faza 46 — the main panel's "Pliki" tile: missing files, folders that are
  unavailable, re-uploads waiting; a link to Ostrzeżenia. Loads on its own
  (an error here does not touch the other tiles).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import Tile from '$lib/admin/dashboard/Tile.svelte';
	import { safeCall } from '$lib/util/dispose';
	import { fetchFilesBadge, type FilesBadge } from './api';

	let {
		token,
		collapsed = false,
		ontoggle
	}: { token: string; collapsed?: boolean; ontoggle?: (id: string) => void } = $props();
	let badge = $state<FilesBadge | null>(null);
	let error = $state<string | null>(null);

	async function load() {
		try {
			badge = await fetchFilesBadge(token);
			error = null;
		} catch {
			error = 'dashboard.error.load_failed';
		}
	}
	onMount(() => {
		void load();
		const timer = setInterval(load, 60_000);
		return () => safeCall('files tile', () => clearInterval(timer));
	});
	const attention = $derived(badge ? badge.missing + badge.alerts : 0);
</script>

<Tile
	id="files"
	title={t('files.tile.title')}
	icon="hard_drive"
	loading={!badge && !error}
	{error}
	onretry={load}
	{collapsed}
	{ontoggle}
	badge={attention ? String(attention) : null}
>
	{#if badge}
		<ul class="space-y-2 text-sm" data-testid="files-tile">
			<li class="flex items-center gap-2 {badge.alerts ? 'text-red-200' : 'text-neutral-300'}">
				<Icon name="hard_drive" class="size-4" />{t('files.tile.alerts', { count: badge.alerts })}
			</li>
			<li class="flex items-center gap-2 {badge.missing ? 'text-amber-200' : 'text-neutral-300'}">
				<Icon name="file_x" class="size-4" />{t('files.tile.missing', { count: badge.missing })}
			</li>
			<li class="flex items-center gap-2 text-neutral-300">
				<Icon name="upload" class="size-4" />{t('files.tile.waiting', { count: badge.waiting })}
			</li>
		</ul>
		<a
			href={resolve('/admin/media/fallback')}
			class="mt-3 inline-flex items-center gap-1 text-xs text-gold underline"
			>{t('files.tile.open')}</a
		>
	{/if}
</Tile>
