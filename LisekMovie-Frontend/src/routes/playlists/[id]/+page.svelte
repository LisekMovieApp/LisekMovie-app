<!--
  Faza 49 — one playlist: play it from the start, where it was left, or
  shuffled; change its name and description; put its items in order (drag
  a row, or the arrows), take items out; delete it. A missing file stays in
  its place, marked "Niedostępne", and playing skips it.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { imageUrl, sized } from '$lib/media/api';
	import { showToast } from '$lib/toast/toast.svelte';
	import { deletePlaylist, fetchPlaylist, playlistErrorKey, updatePlaylist, type PlaylistDetail, type PlaylistItem } from '$lib/playlists/api';
	import { continueAt, firstPlayable, inOrder, moved, watchQuery } from '$lib/playlists/queue';
	import { hoursAndMinutes } from '$lib/playlists/time';

	let token = $state('');
	let list = $state<PlaylistDetail | null>(null);
	let errorKey = $state<string | null>(null);
	let editing = $state(false);
	let name = $state('');
	let description = $state('');
	let confirmDelete = $state(false);
	let dragged = $state<number | null>(null);
	let over = $state<number | null>(null);

	$effect(() => {
		const id = page.params.id ?? '';
		const session = getSessionCookieClientSide() ?? '';
		token = session;
		let alive = true;
		list = null;
		errorKey = null;
		editing = false;
		fetchPlaylist(session, id)
			.then((found) => alive && (list = found))
			.catch((e) => alive && (errorKey = playlistErrorKey(e)));
		return () => {
			alive = false;
		};
	});

	const resume = $derived(list ? continueAt(list.items) : null);
	const first = $derived(list ? firstPlayable(list.items) : null);
	const seconds = $derived(list ? list.items.reduce((sum, i) => sum + (i.duration_seconds ?? 0), 0) : 0);

	function play(item: PlaylistItem | null, seed: number | null = null) {
		if (!item || !list) return;
		// eslint-disable-next-line svelte/no-navigation-without-resolve -- resolved, plus the queue in the query
		void goto(resolve('/watch/[id]', { id: item.id }) + watchQuery(list.id, seed));
	}

	function shuffle() {
		if (!list) return;
		const seed = Math.floor(Math.random() * 1_000_000_000);
		play(firstPlayable(inOrder(list.items, seed)), seed);
	}

	/** Saves a new order (or what is left); the old one comes back when it fails. */
	async function save(items: PlaylistItem[]) {
		if (!list) return;
		const before = list.items;
		list.items = items;
		try {
			await updatePlaylist(token, list.id, { item_ids: items.map((i) => i.id) });
		} catch (e) {
			if (list) list.items = before;
			showToast('error', t(playlistErrorKey(e)));
		}
	}

	function move(from: number, to: number) {
		if (list && to >= 0 && to < list.items.length && from !== to) void save(moved(list.items, from, to));
	}

	function edit() {
		if (!list) return;
		name = list.name;
		description = list.description;
		editing = true;
	}

	async function saveDetails(event: SubmitEvent) {
		event.preventDefault();
		if (!list || !name.trim()) return;
		try {
			await updatePlaylist(token, list.id, { name: name.trim(), description: description.trim() });
			list.name = name.trim();
			list.description = description.trim();
			editing = false;
		} catch (e) {
			showToast('error', t(playlistErrorKey(e)));
		}
	}

	async function remove() {
		if (!list) return;
		try {
			await deletePlaylist(token, list.id);
			await goto(resolve('/playlists'));
		} catch (e) {
			showToast('error', t(playlistErrorKey(e)));
		}
	}

	function subtitle(item: PlaylistItem): string {
		const place = item.season != null && item.episode != null ? t('home.episode_short', { season: item.season, episode: item.episode }) : null;
		const length = item.duration_seconds ? hoursAndMinutes(item.duration_seconds) : null;
		return [place, place ? null : item.year, length].filter(Boolean).join(' · ');
	}

	const button = 'flex items-center gap-2 rounded-md bg-white/10 px-4 py-2 text-sm font-medium text-neutral-100 hover:bg-white/20 disabled:opacity-40';
	const small = 'grid size-8 place-items-center rounded text-neutral-400 hover:bg-white/10 hover:text-gold focus-visible:text-gold disabled:opacity-25';
</script>

<svelte:head><title>{list?.name ?? t('playlists.title')} · LisekMovie</title></svelte:head>

<main class="mx-auto min-h-screen max-w-5xl bg-base px-4 pt-24 pb-16 text-white md:px-8 md:pt-28">
	<a href={resolve('/playlists')} class="mb-4 inline-flex items-center gap-1 text-sm text-neutral-400 hover:text-gold"><Icon name="chevron_left" class="size-4" />{t('playlists.title')}</a>
	{#if errorKey}
		<p class="text-neutral-300" role="alert">{t(errorKey)}</p>
	{:else if list === null}
		<div class="h-10 w-64 animate-pulse rounded bg-surface" aria-busy="true"></div>
	{:else}
		{#if editing}
			<form class="flex max-w-xl flex-col gap-3" onsubmit={saveDetails}>
				<input class="rounded-md border border-neutral-700 bg-black px-3 py-2 text-xl font-semibold focus:border-gold" maxlength="100" aria-label={t('playlists.name')} bind:value={name} />
				<textarea class="min-h-20 rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm focus:border-gold" maxlength="1000" placeholder={t('playlists.description')} aria-label={t('playlists.description')} bind:value={description}></textarea>
				<div class="flex gap-2">
					<button type="submit" disabled={!name.trim()} class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black disabled:opacity-50">{t('playlists.save')}</button>
					<button type="button" class={button} onclick={() => (editing = false)}>{t('playlists.cancel')}</button>
				</div>
			</form>
		{:else}
			<h1 class="text-3xl font-bold tracking-tight break-words md:text-4xl">{list.name}</h1>
			{#if list.description}<p class="mt-2 max-w-prose whitespace-pre-line text-neutral-300">{list.description}</p>{/if}
			<p class="mt-2 text-sm text-neutral-400">{t('playlists.items', { count: list.items.length })}{seconds > 0 ? ` · ${hoursAndMinutes(seconds)}` : ''}</p>
		{/if}
		<div class="mt-5 flex flex-wrap gap-2">
			{#if resume}
				<button type="button" class="flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim" onclick={() => play(resume)} data-testid="playlist-continue"><Icon name="play" class="size-4" />{t('playlists.continue')}</button>
				<button type="button" class={button} disabled={!first} onclick={() => play(first)}>{t('playlists.from_start')}</button>
			{:else}
				<button type="button" class="flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim disabled:opacity-40" disabled={!first} onclick={() => play(first)} data-testid="playlist-play"><Icon name="play" class="size-4" />{t('playlists.play')}</button>
			{/if}
			<button type="button" class={button} disabled={!first} onclick={shuffle}><Icon name="shuffle" class="size-4" />{t('playlists.shuffle')}</button>
			{#if !editing}<button type="button" class={button} onclick={edit}><Icon name="pencil" class="size-4" />{t('playlists.edit')}</button>{/if}
			{#if confirmDelete}
				<button type="button" class="rounded-md bg-red-600 px-4 py-2 text-sm font-medium hover:bg-red-500" onclick={remove}>{t('playlists.delete_confirm')}</button>
				<button type="button" class={button} onclick={() => (confirmDelete = false)}>{t('playlists.cancel')}</button>
			{:else}
				<button type="button" class={button} onclick={() => (confirmDelete = true)}><Icon name="trash" class="size-4" />{t('playlists.delete')}</button>
			{/if}
		</div>

		{#if list.items.length === 0}
			<p class="mt-8 max-w-prose text-neutral-400">{t('playlists.empty_list')}</p>
		{:else}
			<ol class="mt-8 flex flex-col" data-testid="playlist-items">
				{#each list.items as item, i (item.id)}
					<li
						draggable="true"
						class="flex items-center gap-3 border-t border-white/5 px-2 py-2 {over === i && dragged !== i ? 'bg-gold/10' : 'hover:bg-white/5'} {dragged === i ? 'opacity-40' : ''}"
						ondragstart={(e) => {
							dragged = i;
							e.dataTransfer?.setData('text/plain', item.id);
						}}
						ondragover={(e) => {
							if (dragged === null) return;
							e.preventDefault();
							over = i;
						}}
						ondrop={(e) => {
							e.preventDefault();
							if (dragged !== null) move(dragged, i);
							dragged = over = null;
						}}
						ondragend={() => (dragged = over = null)}
					>
						<span class="hidden w-6 cursor-grab text-right text-xs text-neutral-500 tabular-nums sm:block">{i + 1}</span>
						<button type="button" class="relative aspect-video w-24 shrink-0 overflow-hidden rounded bg-surface disabled:opacity-40 sm:w-32" disabled={!item.available} aria-label={t('playlists.play_item', { title: item.series_title ?? item.title })} onclick={() => play(item)}>
							<img {...sized(imageUrl(`/api/media/${item.id}/backdrop`, token), 128, '128px')} alt="" loading="lazy" draggable="false" class="size-full object-cover" onerror={(e) => ((e.currentTarget as HTMLElement).style.visibility = 'hidden')} />
							{#if !item.watched && item.position_seconds > 0 && item.duration_seconds}
								<span class="absolute inset-x-0 bottom-0 h-1 bg-white/20"><span class="block h-full bg-gold" style:width={`${Math.min(100, (item.position_seconds / item.duration_seconds) * 100)}%`}></span></span>
							{/if}
						</button>
						<div class="min-w-0 flex-1">
							<a href={resolve('/media/[id]', { id: item.id })} draggable="false" class="block truncate font-medium hover:text-gold">{item.series_title ?? item.title}</a>
							<p class="flex flex-wrap items-center gap-x-2 text-sm text-neutral-400">
								<span>{subtitle(item)}</span>
								{#if item.watched}<span class="flex items-center gap-1 text-emerald-400"><Icon name="check" class="size-3.5" />{t('playlists.watched')}</span>{/if}
								{#if !item.available}<span class="text-amber-400" data-testid="playlist-unavailable">{t('playlists.unavailable')}</span>{/if}
							</p>
						</div>
						<div class="flex shrink-0 items-center">
							<button type="button" class={small} disabled={i === 0} aria-label={t('playlists.move_up')} onclick={() => move(i, i - 1)}><Icon name="chevron_up" class="size-4" /></button>
							<button type="button" class={small} disabled={i === list.items.length - 1} aria-label={t('playlists.move_down')} onclick={() => move(i, i + 1)}><Icon name="chevron_down" class="size-4" /></button>
							<button type="button" class={small} aria-label={t('playlists.remove_item')} onclick={() => save((list?.items ?? []).filter((other) => other.id !== item.id))}><Icon name="close" class="size-4" /></button>
						</div>
					</li>
				{/each}
			</ol>
		{/if}
	{/if}
</main>
