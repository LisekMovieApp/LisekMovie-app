<!--
  Faza 43 — "Panel główny": the administrator's first page. Live tiles in
  a grid (one column on a phone, two or three on wide screens):
  - shortcuts;
  - who is online (with remote control);
  - server and version;
  - resources;
  - disks and libraries;
  - errors and alerts;
  - activity and the smaller tiles.

  Every tile loads and fails on its own (`Poll`). Folded tiles and the
  panel's choices are kept per administrator on the server.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { browser } from '$app/environment';
	import { t } from '$lib/i18n';
	import { safeCall } from '$lib/util/dispose';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { Poll } from '$lib/admin/dashboard/poll.svelte';
	import OnlineTile from '$lib/admin/dashboard/OnlineTile.svelte';
	import ServerTile from '$lib/admin/dashboard/ServerTile.svelte';
	import ResourcesTile from '$lib/admin/dashboard/ResourcesTile.svelte';
	import StorageTile from '$lib/admin/dashboard/StorageTile.svelte';
	import ErrorsTile from '$lib/admin/dashboard/ErrorsTile.svelte';
	import ActivityTile from '$lib/admin/dashboard/ActivityTile.svelte';
	import OverviewTiles from '$lib/admin/dashboard/OverviewTiles.svelte';
	import FilesTile from '$lib/files/FilesTile.svelte';
	import {
		clearImageCache,
		errorKey,
		fetchActivity,
		fetchErrors,
		fetchOverview,
		fetchPanelSettings,
		fetchResources,
		fetchServer,
		fetchSessions,
		fetchStorage,
		refreshMetadata,
		restartServer,
		savePanelSettings,
		scanLibrary,
		type PanelSettings,
		type Resources
	} from '$lib/admin/dashboard/api';

	// The session is only readable in the browser (nothing loads on the server).
	const token = browser ? (getSessionCookieClientSide() ?? '') : '';
	let settings = $state<PanelSettings>({});
	let note = $state('');
	let confirm = $state<'restart' | 'scan_all' | 'clear_images' | null>(null);
	let online = $state<OnlineTile>();

	// Resources: only the new samples each time, joined to what is here (15 min).
	let resources: Resources | null = null;
	async function loadResources(): Promise<Resources> {
		const since = resources?.samples.at(-1)?.at;
		const fresh = await fetchResources(token, since);
		const samples = [...(resources?.samples ?? []), ...fresh.samples].slice(-450);
		resources = { ...fresh, samples };
		return resources;
	}

	const polls = {
		sessions: new Poll(() => fetchSessions(token), 4000),
		server: new Poll(() => fetchServer(token), 60_000),
		resources: new Poll(loadResources, 3000),
		storage: new Poll(() => fetchStorage(token), 60_000),
		errors: new Poll(() => fetchErrors(token), 15_000),
		activity: new Poll(() => fetchActivity(token), 20_000),
		overview: new Poll(() => fetchOverview(token), 30_000)
	};

	onMount(() => {
		fetchPanelSettings(token)
			.then((s) => (settings = s))
			.catch(() => {});
		for (const p of Object.values(polls)) p.start();
		return () => {
			for (const [name, p] of Object.entries(polls))
				safeCall(`dashboard poll ${name}`, () => p.stop());
		};
	});

	function patch(change: PanelSettings) {
		settings = { ...settings, ...change };
		savePanelSettings(token, settings)
			.then((saved) => (settings = saved))
			.catch(() => {});
		if (change.errors_seen_at || change.hidden_errors) polls.errors.retry();
	}

	function toggle(id: string) {
		const list = settings.collapsed ?? [];
		patch({ collapsed: list.includes(id) ? list.filter((x) => x !== id) : [...list, id] });
	}
	const folded = (id: string) => (settings.collapsed ?? []).includes(id);

	async function run(action: 'restart' | 'scan_all' | 'clear_images' | 'refresh') {
		confirm = null;
		note = '';
		try {
			if (action === 'restart') {
				await restartServer(token);
				note = t('dashboard.shortcuts.restarting');
			} else if (action === 'scan_all') {
				const libraries = polls.storage.data?.libraries ?? [];
				for (const l of libraries) await scanLibrary(token, l.id);
				note = t('dashboard.shortcuts.scans_started', { n: libraries.length });
			} else if (action === 'clear_images') {
				await clearImageCache(token);
				note = t('dashboard.shortcuts.images_cleared');
			} else {
				await refreshMetadata(token);
				note = t('dashboard.tasks.refresh_started');
			}
		} catch (e) {
			note = t(errorKey(e));
		}
	}

	const canRestart = $derived(polls.server.data?.installation.can_restart ?? false);
</script>

<svelte:head><title>{t('dashboard.title')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 pt-6 pb-16 text-white md:px-8" class:kiosk={settings.kiosk}>
	<div class="mx-auto max-w-[110rem]">
		<header class="flex flex-wrap items-end justify-between gap-3">
			<div>
				<h1 class="flex items-center gap-2 text-2xl font-bold md:text-3xl">
					<Icon name="dashboard" class="size-7 text-gold" />{t('dashboard.title')}
				</h1>
				<p class="text-sm text-neutral-400">{t('dashboard.subtitle')}</p>
			</div>
			<label class="flex items-center gap-2 text-xs text-neutral-400">
				<input
					type="checkbox"
					checked={settings.kiosk ?? false}
					onchange={(e) => patch({ kiosk: (e.currentTarget as HTMLInputElement).checked })}
				/>
				{t('dashboard.kiosk')}
			</label>
		</header>

		<nav
			class="mt-5 flex flex-wrap gap-2"
			aria-label={t('dashboard.shortcuts.title')}
			data-testid="shortcuts"
		>
			<button type="button" class="shortcut" onclick={() => (confirm = 'scan_all')}
				><Icon name="search" class="size-4" />{t('dashboard.shortcuts.scan_all')}</button
			>
			<button type="button" class="shortcut" onclick={() => run('refresh')}
				><Icon name="download" class="size-4" />{t('dashboard.shortcuts.refresh_metadata')}</button
			>
			<button type="button" class="shortcut" onclick={() => (confirm = 'clear_images')}
				><Icon name="trash" class="size-4" />{t('dashboard.shortcuts.clear_images')}</button
			>
			<button type="button" class="shortcut" onclick={() => online?.messageAll()}
				><Icon name="message" class="size-4" />{t('dashboard.shortcuts.message_all')}</button
			>
			<button
				type="button"
				class="shortcut"
				disabled={!canRestart}
				title={canRestart ? '' : t('dashboard.shortcuts.restart_unavailable')}
				onclick={() => (confirm = 'restart')}
				><Icon name="refresh" class="size-4" />{t('dashboard.shortcuts.restart')}</button
			>
		</nav>
		{#if note}<p class="mt-2 text-sm text-emerald-300" role="status">{note}</p>{/if}

		<div class="mt-6 grid items-start gap-5 lg:grid-cols-2 xl:grid-cols-3">
			<OnlineTile
				bind:this={online}
				poll={polls.sessions}
				{token}
				collapsed={folded('online')}
				ontoggle={toggle}
			/>
			<ErrorsTile
				poll={polls.errors}
				{settings}
				onsettings={patch}
				collapsed={folded('errors')}
				ontoggle={toggle}
			/>
			<ResourcesTile poll={polls.resources} collapsed={folded('resources')} ontoggle={toggle} />
			<ServerTile poll={polls.server} {token} collapsed={folded('server')} ontoggle={toggle} />
			<StorageTile
				poll={polls.storage}
				{token}
				warn={settings.disk_warn}
				critical={settings.disk_critical}
				collapsed={folded('storage')}
				ontoggle={toggle}
			/>
			<ActivityTile
				poll={polls.activity}
				{token}
				collapsed={folded('activity')}
				ontoggle={toggle}
			/>
			<FilesTile {token} collapsed={folded('files')} ontoggle={toggle} />
			<OverviewTiles poll={polls.overview} {token} collapsed={folded} ontoggle={toggle} />
		</div>
	</div>
</main>

{#if confirm}
	{@const action = confirm}
	<Modal
		title={t(`dashboard.shortcuts.confirm_${action}.title`)}
		size="sm"
		onclose={() => (confirm = null)}
	>
		<p class="text-sm text-neutral-200">{t(`dashboard.shortcuts.confirm_${action}.text`)}</p>
		{#snippet footer()}
			<div class="flex justify-end gap-2">
				<button
					type="button"
					class="rounded-lg px-4 py-2 text-neutral-300 hover:text-white"
					onclick={() => (confirm = null)}>{t('dashboard.cancel')}</button
				>
				<button
					type="button"
					class="rounded-lg px-4 py-2 font-semibold {action === 'restart'
						? 'bg-red-600 text-white hover:bg-red-500'
						: 'bg-gold text-black'}"
					onclick={() => run(action)}
					data-testid="confirm-action"
				>
					{t('dashboard.confirm')}
				</button>
			</div>
		{/snippet}
	</Modal>
{/if}

<style>
	.shortcut {
		display: inline-flex;
		align-items: center;
		gap: 0.45rem;
		border-radius: 0.75rem;
		border: 1px solid rgba(255, 255, 255, 0.12);
		background: rgba(255, 255, 255, 0.03);
		padding: 0.55rem 0.9rem;
		font-size: 0.875rem;
		color: #e5e5e5;
	}
	.shortcut:hover:not(:disabled) {
		border-color: rgba(189, 162, 77, 0.6);
		color: #e8c65a;
	}
	.shortcut:disabled {
		opacity: 0.45;
		cursor: not-allowed;
	}
	.kiosk :global(.dash-tile) {
		font-size: 1.1rem;
	}
</style>
