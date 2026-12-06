<!--
  Faza 28 — a list of tracks: click plays the list from that track; each
  row can be liked, played next, queued or added to a playlist.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { player } from '$lib/player/player.svelte';
	import { clock, setLiked, type Track } from './api';
	import AddToPlaylist from './AddToPlaylist.svelte';

	let {
		tracks,
		token,
		showAlbum = true,
		showArtist = true,
		numbers = false,
		onremove
	}: { tracks: Track[]; token: string; showAlbum?: boolean; showArtist?: boolean; numbers?: boolean; onremove?: (index: number) => void } = $props();

	let menu = $state<string | null>(null);
	let adding = $state<Track[] | null>(null);
	let liked = $state<Record<string, boolean>>({});

	const isLiked = (track: Track) => liked[track.id] ?? track.liked;
	const playingKey = $derived(player.mode === 'music' ? player.current?.key : undefined);

	async function toggleLike(track: Track) {
		const value = !isLiked(track);
		liked[track.id] = value;
		player.markLiked(track.id, value);
		try {
			await setLiked(token, track.id, value);
		} catch {
			liked[track.id] = !value;
		}
	}

	const icon = 'grid size-8 shrink-0 place-items-center rounded-full text-neutral-400 hover:bg-white/10 hover:text-gold';
</script>

{#if tracks.length === 0}
	<p class="py-6 text-sm text-neutral-500">{t('music.no_tracks')}</p>
{:else}
	<ol class="flex flex-col">
		{#each tracks as track, i (track.id + ':' + i)}
			<li class="group relative flex items-center gap-3 rounded-md px-2 py-1.5 hover:bg-white/5 {playingKey === track.id ? 'bg-white/5' : ''}">
				<button type="button" class="flex min-w-0 flex-1 items-center gap-3 text-left" onclick={() => player.playTracks(tracks, i)} aria-label={t('music.play_track', { title: track.title })}>
					<span class="w-7 shrink-0 text-right text-xs text-neutral-500 tabular-nums">
						{#if playingKey === track.id}<span class="inline-flex text-gold" title={t('music.playing_now')}><Icon name="volume" class="size-4" /></span>{:else}{numbers ? (track.track_number ?? '–') : i + 1}{/if}
					</span>
					<span class="min-w-0 flex-1">
						<span class="block truncate text-sm {playingKey === track.id ? 'text-gold' : 'text-neutral-100'}">{track.title}</span>
						{#if showArtist || showAlbum}
							<span class="block truncate text-xs text-neutral-400">
								{showArtist ? track.artist : ''}{showArtist && showAlbum ? ' · ' : ''}{showAlbum ? track.album : ''}
							</span>
						{/if}
					</span>
				</button>
				<button type="button" class={icon} aria-pressed={isLiked(track)} aria-label={isLiked(track) ? t('player.unlike') : t('player.like')} onclick={() => toggleLike(track)}>
					<Icon name={isLiked(track) ? 'heart_filled' : 'heart'} class="size-4 {isLiked(track) ? 'text-gold' : ''}" />
				</button>
				<span class="w-12 shrink-0 text-right text-xs text-neutral-500 tabular-nums">{clock(track.duration_seconds)}</span>
				<button type="button" class={icon} aria-haspopup="menu" aria-expanded={menu === track.id + i} aria-label={t('music.more')} onclick={() => (menu = menu === track.id + i ? null : track.id + i)}>
					<Icon name="more" class="size-4" />
				</button>
				{#if menu === track.id + i}
					<div class="absolute top-full right-2 z-20 mt-1 w-56 rounded-md border border-white/10 bg-base py-1 shadow-xl" role="menu">
						<button type="button" role="menuitem" class="block w-full px-3 py-1.5 text-left text-sm text-neutral-200 hover:bg-white/5" onclick={() => ((menu = null), player.enqueue([track], true))}>{t('music.play_next')}</button>
						<button type="button" role="menuitem" class="block w-full px-3 py-1.5 text-left text-sm text-neutral-200 hover:bg-white/5" onclick={() => ((menu = null), player.enqueue([track]))}>{t('music.add_to_queue')}</button>
						<button type="button" role="menuitem" class="block w-full px-3 py-1.5 text-left text-sm text-neutral-200 hover:bg-white/5" onclick={() => ((menu = null), (adding = [track]))}>{t('music.add_to_playlist')}</button>
						<a role="menuitem" class="block px-3 py-1.5 text-sm text-neutral-200 hover:bg-white/5" href={resolve('/music/album/[id]', { id: track.album_id })}>{t('music.go_to_album')}</a>
						<a role="menuitem" class="block px-3 py-1.5 text-sm text-neutral-200 hover:bg-white/5" href={resolve('/music/artist/[id]', { id: track.artist_id })}>{t('music.go_to_artist')}</a>
						{#if onremove}
							<button type="button" role="menuitem" class="block w-full px-3 py-1.5 text-left text-sm text-red-400 hover:bg-white/5" onclick={() => ((menu = null), onremove(i))}>{t('music.remove_from_playlist')}</button>
						{/if}
					</div>
				{/if}
			</li>
		{/each}
	</ol>
{/if}

{#if adding}
	<AddToPlaylist {token} tracks={adding} onclose={() => (adding = null)} />
{/if}
