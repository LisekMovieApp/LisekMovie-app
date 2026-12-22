<!--
  Faza 49 — the account's playlists of films and episodes: cards with a
  cover made of the first posters, and a new playlist.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { navGroup } from '$lib/spatial/spatial';
	import { imageUrl, sized } from '$lib/media/api';
	import { createPlaylist, fetchPlaylists, playlistErrorKey, type Playlist } from '$lib/playlists/api';
	import { hoursAndMinutes } from '$lib/playlists/time';

	let token = $state('');
	let playlists = $state<Playlist[] | null>(null);
	let failed = $state(false);
	let creating = $state(false);
	let busy = $state(false);
	let name = $state('');
	let error = $state<string | null>(null);

	async function load() {
		token = getSessionCookieClientSide() ?? '';
		playlists = null;
		failed = false;
		try {
			playlists = await fetchPlaylists(token);
		} catch {
			failed = true;
		}
	}
	onMount(load);

	async function create(event: SubmitEvent) {
		event.preventDefault();
		const clean = name.trim();
		if (!clean || busy) return;
		busy = true;
		error = null;
		try {
			const { id } = await createPlaylist(token, clean);
			await goto(resolve('/playlists/[id]', { id }));
		} catch (e) {
			error = playlistErrorKey(e);
			busy = false;
		}
	}
</script>

<svelte:head><title>{t('playlists.title')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 pt-24 pb-16 text-white md:px-8 md:pt-28">
	<div class="mb-6 flex flex-wrap items-center gap-4">
		<h1 class="text-3xl font-bold tracking-tight md:text-4xl">{t('playlists.title')}</h1>
		<button type="button" class="flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim" aria-expanded={creating} onclick={() => (creating = !creating)}>
			<Icon name="plus" class="size-4" />{t('playlists.new')}
		</button>
	</div>
	{#if creating}
		<form class="mb-6 flex max-w-md gap-2" onsubmit={create}>
			<input autofocus class="min-w-0 flex-1 rounded-md border border-neutral-700 bg-black px-3 py-2 text-neutral-100 focus:border-gold" maxlength="100" placeholder={t('playlists.name')} aria-label={t('playlists.name')} bind:value={name} />
			<button type="submit" disabled={busy || !name.trim()} class="rounded-md bg-white/90 px-4 py-2 text-sm font-medium text-black disabled:opacity-50">{t('playlists.create')}</button>
		</form>
	{/if}
	{#if error}<p class="mb-4 text-sm text-red-400" role="alert">{t(error)}</p>{/if}

	{#if failed}
		<div class="flex flex-col items-start gap-3" role="alert">
			<p class="text-neutral-300">{t('playlists.errors.failed')}</p>
			<button type="button" class="rounded-md bg-white/10 px-4 py-2 hover:bg-white/20" onclick={load}>{t('home.retry')}</button>
		</div>
	{:else if playlists === null}
		<div class="grid grid-cols-2 gap-x-3 gap-y-6 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-6" aria-busy="true">
			{#each { length: 6 } as _, i (i)}<div class="aspect-square animate-pulse rounded-md bg-surface"></div>{/each}
		</div>
	{:else if playlists.length === 0}
		<p class="max-w-prose text-neutral-400">{t('playlists.empty')}</p>
	{:else}
		<div class="grid grid-cols-2 gap-x-3 gap-y-6 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-6" use:navGroup data-testid="playlists">
			{#each playlists as p (p.id)}
				<a href={resolve('/playlists/[id]', { id: p.id })} class="group rounded-md focus-visible:outline-gold">
					<div class="grid aspect-square overflow-hidden rounded-md bg-surface ring-1 ring-white/10 transition group-hover:ring-gold/70 {p.cover_items.length > 1 ? 'grid-cols-2 grid-rows-2' : ''}">
						{#each p.cover_items as id (id)}
							<img {...sized(imageUrl(`/api/media/${id}/poster`, token), 160, '25vw')} alt="" loading="lazy" class="size-full object-cover" onerror={(e) => ((e.currentTarget as HTMLElement).style.visibility = 'hidden')} />
						{:else}
							<div class="grid place-items-center text-neutral-600"><Icon name="list_plus" class="size-12" /></div>
						{/each}
					</div>
					<p class="mt-2 truncate font-medium">{p.name}</p>
					<p class="text-sm text-neutral-400">{t('playlists.items', { count: p.item_count })}{p.duration_seconds > 0 ? ` · ${hoursAndMinutes(p.duration_seconds)}` : ''}</p>
				</a>
			{/each}
		</div>
	{/if}
</main>
