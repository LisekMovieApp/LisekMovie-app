<!--
  Faza 28 — a music library: albums, artists, tracks, genres, recently
  added, the account's playlists and liked tracks. The search box filters
  the current tab (case and Polish letters do not matter).
-->
<script lang="ts">
	import { sized } from '$lib/media/api';
	import ListError from '$lib/components/ListError.svelte';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import LibraryTitle from '$lib/libraries/LibraryTitle.svelte';
	import { player } from '$lib/player/player.svelte';
	import AlbumGrid from './AlbumGrid.svelte';
	import TrackList from './TrackList.svelte';
	import {
		ALBUM_SORTS,
		coverUrl,
		createPlaylist,
		fetchAlbums,
		fetchArtists,
		fetchGenres,
		fetchLiked,
		fetchPlaylists,
		fetchTracks,
		type Album,
		type AlbumSort,
		type Artist,
		type Genre,
		type Playlist,
		type Track
	} from './api';

	let { libraryId, name, subtitle = null, token }: { libraryId: string; name: string; subtitle?: string | null; token: string } = $props();

	const TABS = ['albums', 'artists', 'tracks', 'genres', 'recent', 'playlists', 'liked'] as const;
	type Tab = (typeof TABS)[number];
	let tab = $state<Tab>('albums');
	let q = $state('');
	let sort = $state<AlbumSort>('title');
	let genre = $state<string | null>(null);
	let failed = $state<unknown>(null);
	let attempt = $state(0);
	let loading = $state(true);
	let albums = $state<Album[]>([]);
	let artists = $state<Artist[]>([]);
	let tracks = $state<Track[]>([]);
	let genres = $state<Genre[]>([]);
	let playlists = $state<Playlist[]>([]);
	let brokenArtist = $state<Record<string, boolean>>({});
	let newName = $state('');
	let createError = $state<string | null>(null);
	let timer: ReturnType<typeof setTimeout> | undefined;
	let search = $state('');

	function onSearch() {
		clearTimeout(timer);
		timer = setTimeout(() => (search = q.trim()), 250);
	}

	$effect(() => {
		const [id, current, text, order, g] = [libraryId, tab, search, sort, genre];
		void attempt;
		let alive = true;
		loading = true;
		failed = null;
		const job: Promise<unknown> =
			current === 'albums'
				? fetchAlbums(token, id, { sort: order, q: text, genre: g ?? undefined }).then((r) => alive && (albums = r))
				: current === 'recent'
					? fetchAlbums(token, id, { sort: 'recent', limit: 60 }).then((r) => alive && (albums = r))
					: current === 'artists'
						? fetchArtists(token, id, text).then((r) => alive && (artists = r))
						: current === 'tracks'
							? fetchTracks(token, id, { q: text, genre: g ?? undefined, limit: 1000 }).then((r) => alive && (tracks = r))
							: current === 'genres'
								? fetchGenres(token, id).then((r) => alive && (genres = r))
								: current === 'playlists'
									? fetchPlaylists(token).then((r) => alive && (playlists = r))
									: fetchLiked(token).then((r) => alive && (tracks = r));
		job.catch((error) => alive && (failed = error ?? true)).finally(() => alive && (loading = false));
		return () => {
			alive = false;
		};
	});

	function pickGenre(name: string) {
		genre = name;
		tab = 'albums';
	}

	async function newPlaylist(event: SubmitEvent) {
		event.preventDefault();
		const clean = newName.trim();
		createError = null;
		if (!clean) return (createError = 'music.playlist_name_required');
		if (clean.length > 100) return (createError = 'music.playlist_name_too_long');
		try {
			await createPlaylist(token, clean);
			newName = '';
			playlists = await fetchPlaylists(token);
		} catch {
			createError = 'music.save_failed';
		}
	}

	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-1.5 text-sm text-neutral-100 focus:border-gold';
</script>

<div class="mx-auto max-w-6xl px-4 md:px-8">
	<LibraryTitle {name} {subtitle} />

	<div class="mt-4 flex flex-wrap items-center gap-2" role="tablist" aria-label={t('music.views')}>
		{#each TABS as id (id)}
			<button type="button" role="tab" aria-selected={tab === id} class="rounded-full px-3 py-1 text-sm {tab === id ? 'bg-gold text-black' : 'bg-white/5 text-neutral-300 hover:bg-white/10'}" onclick={() => (tab = id)}>
				{t(`music.tab.${id}`)}
			</button>
		{/each}
	</div>

	{#if tab === 'albums' || tab === 'artists' || tab === 'tracks'}
		<div class="mt-4 flex flex-wrap items-center gap-3">
			<input type="search" class="{field} w-64 max-w-full" placeholder={t('music.search')} aria-label={t('music.search')} bind:value={q} oninput={onSearch} />
			{#if tab === 'albums'}
				<label class="flex items-center gap-2 text-sm text-neutral-400">
					{t('music.sort')}
					<select class={field} bind:value={sort}>
						{#each ALBUM_SORTS as s (s)}<option value={s}>{t(`music.sorts.${s}`)}</option>{/each}
					</select>
				</label>
			{/if}
			{#if genre && (tab === 'albums' || tab === 'tracks')}
				<button type="button" class="flex items-center gap-1 rounded-full bg-white/10 px-3 py-1 text-sm text-neutral-100" onclick={() => (genre = null)}>
					{genre}<Icon name="close" class="size-3.5" /><span class="sr-only">{t('music.clear_genre')}</span>
				</button>
			{/if}
		</div>
	{/if}

	<div class="mt-5" role="tabpanel">
		{#if failed}
			<ListError error={failed} message={t('music.load_failed')} onretry={() => attempt++} />
		{:else if loading}
			<div class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6" aria-busy="true">
				{#each { length: 12 } as _, i (i)}<div class="aspect-square animate-pulse rounded-lg bg-surface"></div>{/each}
			</div>
		{:else if tab === 'albums' || tab === 'recent'}
			{#if albums.length === 0 && !search && !genre}
				<p class="text-sm text-neutral-500">{t('music.empty_library')}</p>
			{:else}
				<AlbumGrid {albums} {token} />
			{/if}
		{:else if tab === 'artists'}
			{#if artists.length === 0}
				<p class="text-sm text-neutral-500">{t('music.no_artists')}</p>
			{:else}
				<ul class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6">
					{#each artists as artist (artist.id)}
						<li>
							<a href={resolve('/music/artist/[id]', { id: artist.id })} class="group block text-center">
								<div class="mx-auto aspect-square w-full overflow-hidden rounded-full bg-surface">
									{#if artist.cover_album_id && !brokenArtist[artist.id]}
										<img {...sized(coverUrl(artist.cover_album_id, token), 200, '(min-width: 1024px) 200px, 40vw')} alt="" loading="lazy" class="size-full object-cover" onerror={() => (brokenArtist[artist.id] = true)} />
									{:else}
										<div class="grid size-full place-items-center text-neutral-600"><Icon name="user" class="size-10" /></div>
									{/if}
								</div>
								<p class="mt-2 truncate text-sm font-medium text-neutral-100 group-hover:text-gold">{artist.name}</p>
								<p class="text-xs text-neutral-500">{t('music.counts', { albums: artist.album_count, tracks: artist.track_count })}</p>
							</a>
						</li>
					{/each}
				</ul>
			{/if}
		{:else if tab === 'tracks' || tab === 'liked'}
			{#if tracks.length > 0}
				<div class="mb-3 flex gap-2">
					<button type="button" class="flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black" onclick={() => player.playTracks(tracks)}><Icon name="play" class="size-4" />{t('music.play_all')}</button>
					<button type="button" class="flex items-center gap-2 rounded-md border border-neutral-700 px-4 py-2 text-sm text-neutral-200 hover:border-gold-dim" onclick={() => (player.shuffle || player.toggleShuffle(), player.playTracks(tracks))}><Icon name="shuffle" class="size-4" />{t('music.shuffle_all')}</button>
				</div>
			{/if}
			{#if tab === 'liked' && tracks.length === 0}
				<p class="text-sm text-neutral-500">{t('music.no_liked')}</p>
			{:else}
				<TrackList {tracks} {token} />
			{/if}
		{:else if tab === 'genres'}
			{#if genres.length === 0}
				<p class="text-sm text-neutral-500">{t('music.no_genres')}</p>
			{:else}
				<ul class="grid grid-cols-2 gap-3 sm:grid-cols-3 md:grid-cols-4">
					{#each genres as g (g.name)}
						<li>
							<button type="button" class="w-full rounded-lg border border-white/10 bg-surface/70 px-4 py-3 text-left hover:border-gold-dim" onclick={() => pickGenre(g.name)}>
								<span class="block truncate text-sm font-medium text-neutral-100">{g.name}</span>
								<span class="text-xs text-neutral-500">{t('music.counts', { albums: g.album_count, tracks: g.track_count })}</span>
							</button>
						</li>
					{/each}
				</ul>
			{/if}
		{:else}
			<form class="mb-4 flex max-w-md gap-2" onsubmit={newPlaylist}>
				<input class="{field} min-w-0 flex-1" maxlength="100" placeholder={t('music.new_playlist')} aria-label={t('music.new_playlist')} bind:value={newName} />
				<button type="submit" class="rounded-md bg-gold px-3 py-1.5 text-sm font-medium text-black">{t('music.create')}</button>
			</form>
			{#if createError}<p class="mb-3 text-sm text-red-400" role="alert">{t(createError)}</p>{/if}
			{#if playlists.length === 0}
				<p class="text-sm text-neutral-500">{t('music.no_playlists')}</p>
			{:else}
				<ul class="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
					{#each playlists as p (p.id)}
						<li>
							<a href={resolve('/music/playlist/[id]', { id: p.id })} class="flex items-center gap-3 rounded-lg border border-white/10 bg-surface/70 px-4 py-3 hover:border-gold-dim">
								<Icon name="queue" class="size-6 text-gold" />
								<span class="min-w-0 flex-1">
									<span class="block truncate text-sm font-medium text-neutral-100">{p.name}</span>
									<span class="text-xs text-neutral-500">{t('music.track_count', { n: p.track_count })}</span>
								</span>
							</a>
						</li>
					{/each}
				</ul>
			{/if}
		{/if}
	</div>
</div>
