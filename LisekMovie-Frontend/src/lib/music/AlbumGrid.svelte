<!--
  Faza 28 — album covers in a grid; the button on the cover plays the album.
-->
<script lang="ts">
	import { sized } from '$lib/media/api';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { player } from '$lib/player/player.svelte';
	import { coverUrl, fetchAlbum, type Album } from './api';

	let { albums, token, showArtist = true }: { albums: Album[]; token: string; showArtist?: boolean } = $props();
	let broken = $state<Record<string, boolean>>({});

	async function play(album: Album) {
		try {
			const detail = await fetchAlbum(token, album.id);
			player.playTracks(detail.tracks);
		} catch {
			/* the album page shows the error */
		}
	}
</script>

{#if albums.length === 0}
	<p class="py-6 text-sm text-neutral-500">{t('music.no_albums')}</p>
{:else}
	<ul class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6">
		{#each albums as album (album.id)}
			<li class="group">
				<div class="relative aspect-square overflow-hidden rounded-lg bg-surface">
					<a href={resolve('/music/album/[id]', { id: album.id })} class="block size-full" aria-label={album.title}>
						{#if album.has_cover && !broken[album.id]}
							<img {...sized(coverUrl(album.id, token), 200, '(min-width: 1024px) 200px, 40vw')} alt="" loading="lazy" class="size-full object-cover transition-transform group-hover:scale-105" onerror={() => (broken[album.id] = true)} />
						{:else}
							<div class="grid size-full place-items-center text-neutral-600"><Icon name="music" class="size-10" /></div>
						{/if}
					</a>
					<button type="button" class="absolute right-2 bottom-2 grid size-10 place-items-center rounded-full bg-gold text-black opacity-0 shadow-lg transition-opacity group-focus-within:opacity-100 group-hover:opacity-100" aria-label={t('music.play_album', { title: album.title })} onclick={() => play(album)}>
						<Icon name="play" class="size-5" />
					</button>
				</div>
				<a href={resolve('/music/album/[id]', { id: album.id })} class="mt-2 block truncate text-sm font-medium text-neutral-100 hover:text-gold">{album.title}</a>
				<p class="truncate text-xs text-neutral-400">
					{showArtist ? album.artist : ''}{showArtist && album.year ? ' · ' : ''}{album.year ?? ''}
				</p>
			</li>
		{/each}
	</ul>
{/if}
