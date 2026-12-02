<!--
  Faza 28 — one of the account's playlists: play, rename, reorder,
  remove tracks, delete.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { player } from '$lib/player/player.svelte';
	import TrackList from '$lib/music/TrackList.svelte';
	import { moveItem } from '$lib/music/queue';
	import { clock, deletePlaylist, fetchPlaylist, updatePlaylist, type PlaylistDetail } from '$lib/music/api';

	let token = $state('');
	let detail = $state<PlaylistDetail | null>(null);
	let failed = $state(false);
	let renaming = $state(false);
	let name = $state('');
	let error = $state<string | null>(null);
	let confirmDelete = $state(false);
	let reorder = $state(false);

	$effect(() => {
		const id = page.params.id ?? '';
		// Faza 32: read the session into a local; reading `token` after
		// writing it made this effect run twice (two identical requests).
		const session = getSessionCookieClientSide() ?? '';
		token = session;
		let alive = true;
		detail = null;
		failed = false;
		fetchPlaylist(session, id)
			.then((d) => alive && (detail = d))
			.catch(() => alive && (failed = true));
		return () => {
			alive = false;
		};
	});

	async function saveTracks(next: PlaylistDetail['tracks']) {
		if (!detail) return;
		const before = detail.tracks;
		detail.tracks = next;
		try {
			await updatePlaylist(token, detail.id, { track_ids: next.map((t) => t.id) });
		} catch {
			detail.tracks = before;
			error = 'music.save_failed';
		}
	}

	async function rename(event: SubmitEvent) {
		event.preventDefault();
		if (!detail) return;
		const clean = name.trim();
		if (!clean) return (error = 'music.playlist_name_required');
		if (clean.length > 100) return (error = 'music.playlist_name_too_long');
		try {
			await updatePlaylist(token, detail.id, { name: clean });
			detail.name = clean;
			renaming = false;
			error = null;
		} catch {
			error = 'music.save_failed';
		}
	}

	async function remove() {
		if (!detail) return;
		try {
			await deletePlaylist(token, detail.id);
			await goto(resolve('/'));
		} catch {
			error = 'music.save_failed';
		}
	}

	const button = 'flex items-center gap-2 rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim';
</script>

<svelte:head><title>{detail?.name ?? t('music.playlist')}</title></svelte:head>

<main class="mx-auto min-h-screen bg-base max-w-5xl px-4 pt-24 pb-10 md:px-8">
	{#if failed}
		<p class="text-sm text-red-400" role="alert">{t('music.playlist_failed')}</p>
	{:else if detail === null}
		<div class="h-10 w-64 animate-pulse rounded bg-surface" aria-busy="true"></div>
	{:else}
		<p class="text-xs tracking-wide text-neutral-400 uppercase">{t('music.playlist')}</p>
		{#if renaming}
			<form class="mt-1 flex max-w-md gap-2" onsubmit={rename}>
				<input class="min-w-0 flex-1 rounded-md border border-neutral-700 bg-black px-3 py-2 text-neutral-100 focus:border-gold" maxlength="100" bind:value={name} aria-label={t('music.playlist_name')} />
				<button type="submit" class="rounded-md bg-gold px-3 py-2 text-sm font-medium text-black">{t('music.save')}</button>
				<button type="button" class="text-sm text-neutral-400" onclick={() => (renaming = false)}>{t('music.cancel')}</button>
			</form>
		{:else}
			<h1 class="mt-1 text-3xl font-bold text-neutral-50">{detail.name}</h1>
		{/if}
		<p class="mt-1 text-sm text-neutral-400">{t('music.track_count', { n: detail.tracks.length })} · {clock(detail.tracks.reduce((s, t) => s + (t.duration_seconds ?? 0), 0))}</p>
		<div class="mt-4 flex flex-wrap gap-2">
			<button type="button" disabled={detail.tracks.length === 0} class="flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black disabled:opacity-50" onclick={() => player.playTracks(detail?.tracks ?? [])}><Icon name="play" class="size-4" />{t('music.play')}</button>
			<button type="button" class={button} onclick={() => ((renaming = true), (name = detail?.name ?? ''))}>{t('music.rename')}</button>
			<button type="button" class={button} aria-pressed={reorder} onclick={() => (reorder = !reorder)}>{t('music.reorder')}</button>
			{#if confirmDelete}
				<button type="button" class="rounded-md bg-red-600 px-3 py-1.5 text-sm text-white" onclick={remove}>{t('music.delete_confirm')}</button>
				<button type="button" class={button} onclick={() => (confirmDelete = false)}>{t('music.cancel')}</button>
			{:else}
				<button type="button" class={button} onclick={() => (confirmDelete = true)}><Icon name="trash" class="size-4" />{t('music.delete_playlist')}</button>
			{/if}
		</div>
		{#if error}<p class="mt-2 text-sm text-red-400" role="alert">{t(error)}</p>{/if}

		<section class="mt-6">
			{#if detail.tracks.length === 0}
				<p class="text-sm text-neutral-500">{t('music.playlist_empty')}</p>
			{:else if reorder}
				<ol class="flex flex-col">
					{#each detail.tracks as track, i (track.id + ':' + i)}
						<li class="flex items-center gap-2 rounded px-2 py-1 hover:bg-white/5">
							<span class="w-6 text-right text-xs text-neutral-500">{i + 1}</span>
							<span class="min-w-0 flex-1 truncate text-sm text-neutral-100">{track.title} <span class="text-neutral-500">· {track.artist}</span></span>
							<button type="button" class="rounded p-1 text-neutral-400 hover:text-gold disabled:opacity-30" disabled={i === 0} aria-label={t('player.move_up')} onclick={() => saveTracks(moveItem(detail?.tracks ?? [], i, i - 1))}><Icon name="chevron_left" class="size-4 rotate-90" /></button>
							<button type="button" class="rounded p-1 text-neutral-400 hover:text-gold disabled:opacity-30" disabled={i === detail.tracks.length - 1} aria-label={t('player.move_down')} onclick={() => saveTracks(moveItem(detail?.tracks ?? [], i, i + 1))}><Icon name="chevron_right" class="size-4 rotate-90" /></button>
							<button type="button" class="rounded p-1 text-neutral-400 hover:text-red-400" aria-label={t('music.remove_from_playlist')} onclick={() => saveTracks((detail?.tracks ?? []).filter((_, j) => j !== i))}><Icon name="close" class="size-4" /></button>
						</li>
					{/each}
				</ol>
			{:else}
				<TrackList tracks={detail.tracks} {token} onremove={(i) => saveTracks((detail?.tracks ?? []).filter((_, j) => j !== i))} />
			{/if}
		</section>
	{/if}
</main>
