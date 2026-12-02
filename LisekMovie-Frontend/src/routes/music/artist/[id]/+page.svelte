<!--
  Faza 28 — one artist: popular tracks, their albums, and albums of others
  (compilations) they appear on.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { player } from '$lib/player/player.svelte';
	import AlbumGrid from '$lib/music/AlbumGrid.svelte';
	import TrackList from '$lib/music/TrackList.svelte';
	import { fetchAlbum, fetchArtist, type ArtistDetail, type Track } from '$lib/music/api';

	let token = $state('');
	let detail = $state<ArtistDetail | null>(null);
	let failed = $state(false);

	$effect(() => {
		const id = page.params.id ?? '';
		// Faza 32: read the session into a local; reading `token` after
		// writing it made this effect run twice (two identical requests).
		const session = getSessionCookieClientSide() ?? '';
		token = session;
		let alive = true;
		detail = null;
		failed = false;
		fetchArtist(session, id)
			.then((d) => alive && (detail = d))
			.catch(() => alive && (failed = true));
		return () => {
			alive = false;
		};
	});

	async function playAll() {
		if (!detail) return;
		const all: Track[] = [];
		for (const album of detail.albums) {
			try {
				all.push(...(await fetchAlbum(token, album.id)).tracks);
			} catch {
				/* skip an album that failed */
			}
		}
		player.playTracks(all);
	}
</script>

<svelte:head><title>{detail?.name ?? t('music.artist')}</title></svelte:head>

<main class="mx-auto min-h-screen bg-base max-w-6xl px-4 pt-24 pb-10 md:px-8">
	{#if failed}
		<p class="text-sm text-red-400" role="alert">{t('music.artist_failed')}</p>
	{:else if detail === null}
		<div class="h-10 w-64 animate-pulse rounded bg-surface" aria-busy="true"></div>
	{:else}
		<p class="text-xs tracking-wide text-neutral-400 uppercase">{t('music.artist')}</p>
		<h1 class="mt-1 text-3xl font-bold text-neutral-50 md:text-4xl">{detail.name}</h1>
		{#if detail.albums.length > 0}
			<button type="button" class="mt-4 flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black" onclick={playAll}><Icon name="play" class="size-4" />{t('music.play_all')}</button>
		{/if}
		{#if detail.top_tracks.length > 0}
			<section class="mt-8">
				<h2 class="mb-2 text-lg font-semibold text-neutral-100">{t('music.top_tracks')}</h2>
				<TrackList tracks={detail.top_tracks} {token} showArtist={false} />
			</section>
		{/if}
		<section class="mt-8">
			<h2 class="mb-3 text-lg font-semibold text-neutral-100">{t('music.albums')}</h2>
			<AlbumGrid albums={detail.albums} {token} showArtist={false} />
		</section>
		{#if detail.appears_on.length > 0}
			<section class="mt-8">
				<h2 class="mb-3 text-lg font-semibold text-neutral-100">{t('music.appears_on')}</h2>
				<AlbumGrid albums={detail.appears_on} {token} />
			</section>
		{/if}
	{/if}
</main>
