<!--
  Faza 28 — one album: cover, album artist, year, genre and its tracks
  (by disc when there are several).
-->
<script lang="ts">
	import { sized } from '$lib/media/api';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { player } from '$lib/player/player.svelte';
	import TrackList from '$lib/music/TrackList.svelte';
	import AddToPlaylist from '$lib/music/AddToPlaylist.svelte';
	import { byDisc, coverUrl, fetchAlbum, total, type AlbumDetail } from '$lib/music/api';

	let token = $state('');
	let detail = $state<AlbumDetail | null>(null);
	let failed = $state(false);
	let broken = $state(false);
	let adding = $state(false);

	$effect(() => {
		const id = page.params.id ?? '';
		// Faza 32: read the session into a local; reading `token` after
		// writing it made this effect run twice (two identical requests).
		const session = getSessionCookieClientSide() ?? '';
		token = session;
		let alive = true;
		detail = null;
		failed = false;
		fetchAlbum(session, id)
			.then((d) => alive && (detail = d))
			.catch(() => alive && (failed = true));
		return () => {
			alive = false;
		};
	});

	const discs = $derived(detail ? byDisc(detail.tracks) : []);
	const length = $derived(total(detail?.album.duration_seconds));
</script>

<svelte:head><title>{detail ? `${detail.album.title} — ${detail.album.artist}` : t('music.album')}</title></svelte:head>

<main class="mx-auto min-h-screen bg-base max-w-5xl px-4 pt-24 pb-10 md:px-8">
	{#if failed}
		<p class="text-sm text-red-400" role="alert">{t('music.album_failed')}</p>
	{:else if detail === null}
		<div class="flex gap-6" aria-busy="true"><div class="size-48 animate-pulse rounded-lg bg-surface"></div><div class="h-8 w-64 animate-pulse rounded bg-surface"></div></div>
	{:else}
		{@const album = detail.album}
		<header class="flex flex-col gap-6 sm:flex-row sm:items-end">
			<div class="size-48 shrink-0 overflow-hidden rounded-lg bg-surface shadow-xl md:size-56">
				{#if album.has_cover && !broken}
					<img {...sized(coverUrl(album.id, token), 300)} alt="" class="size-full object-cover" onerror={() => (broken = true)} />
				{:else}
					<div class="grid size-full place-items-center text-neutral-600"><Icon name="music" class="size-16" /></div>
				{/if}
			</div>
			<div class="min-w-0">
				<p class="text-xs tracking-wide text-neutral-400 uppercase">{album.compilation ? t('music.compilation') : t('music.album')}</p>
				<h1 class="mt-1 text-3xl font-bold text-neutral-50 md:text-4xl">{album.title}</h1>
				<p class="mt-2 text-sm text-neutral-300">
					<a href={resolve('/music/artist/[id]', { id: album.artist_id })} class="font-medium hover:text-gold">{album.artist}</a>
					{#if album.year}· {album.year}{/if}
					{#if album.genre}· {album.genre}{/if}
					· {t('music.track_count', { n: album.track_count })} · {length.h > 0 ? t('music.hours_minutes', length) : t('music.minutes', length)}
				</p>
				<div class="mt-4 flex flex-wrap gap-2">
					<button type="button" class="flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black" onclick={() => player.playTracks(detail?.tracks ?? [])}><Icon name="play" class="size-4" />{t('music.play')}</button>
					<button type="button" class="flex items-center gap-2 rounded-md border border-neutral-700 px-4 py-2 text-sm text-neutral-200 hover:border-gold-dim" onclick={() => player.enqueue(detail?.tracks ?? [])}><Icon name="queue" class="size-4" />{t('music.add_to_queue')}</button>
					<button type="button" class="flex items-center gap-2 rounded-md border border-neutral-700 px-4 py-2 text-sm text-neutral-200 hover:border-gold-dim" onclick={() => (adding = true)}><Icon name="plus" class="size-4" />{t('music.add_to_playlist')}</button>
				</div>
			</div>
		</header>

		<section class="mt-8">
			{#each discs as disc (disc.disc)}
				{#if discs.length > 1}<h2 class="mt-4 mb-1 text-sm font-semibold text-neutral-400">{t('music.disc', { n: disc.disc })}</h2>{/if}
				<TrackList tracks={disc.tracks} {token} numbers showAlbum={false} showArtist={album.compilation} />
			{/each}
		</section>
	{/if}
</main>

{#if adding && detail}
	<AddToPlaylist {token} tracks={detail.tracks} onclose={() => (adding = false)} />
{/if}
