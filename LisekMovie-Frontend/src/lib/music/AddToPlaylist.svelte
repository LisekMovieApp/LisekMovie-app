<!--
  Faza 28 — adds tracks to one of the account's playlists, or to a new one.
-->
<script lang="ts">
	import { lockScroll } from '$lib/components/Modal.svelte';
	import { t } from '$lib/i18n';
	import { addToPlaylist, createPlaylist, fetchPlaylists, type Playlist, type Track } from './api';

	let { token, tracks, onclose }: { token: string; tracks: Track[]; onclose: () => void } = $props();

	let playlists = $state<Playlist[] | null>(null);
	let name = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);
	let done = $state<string | null>(null);

	$effect(() => {
		fetchPlaylists(token)
			.then((p) => (playlists = p))
			.catch(() => (error = 'music.playlists_failed'));
	});

	const ids = $derived(tracks.map((t) => t.id));

	async function add(playlist: Playlist) {
		busy = true;
		error = null;
		try {
			await addToPlaylist(token, playlist.id, ids);
			done = playlist.name;
			setTimeout(onclose, 700);
		} catch {
			error = 'music.save_failed';
		} finally {
			busy = false;
		}
	}

	async function create(event: SubmitEvent) {
		event.preventDefault();
		const clean = name.trim();
		if (!clean) return (error = 'music.playlist_name_required');
		if (clean.length > 100) return (error = 'music.playlist_name_too_long');
		busy = true;
		error = null;
		try {
			await createPlaylist(token, clean, ids);
			done = clean;
			setTimeout(onclose, 700);
		} catch {
			error = 'music.save_failed';
		} finally {
			busy = false;
		}
	}

	// Faza 29: the page behind does not scroll while this is open.
	$effect(() => lockScroll());
</script>

<div class="fixed inset-0 z-50 grid place-items-center bg-black/70 p-4" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
	<div class="w-full max-w-sm rounded-xl border border-white/10 bg-base p-5 shadow-2xl max-h-[calc(100dvh-2rem)] overflow-y-auto overscroll-contain" role="dialog" aria-modal="true" aria-labelledby="add-playlist-title">
		<h2 id="add-playlist-title" class="text-lg font-semibold text-neutral-100">{t('music.add_to_playlist')}</h2>
		{#if done}
			<p class="mt-3 text-sm text-gold" role="status">{t('music.added_to', { name: done })}</p>
		{:else}
			{#if playlists === null && !error}
				<p class="mt-3 text-sm text-neutral-500">{t('player.loading')}</p>
			{:else if playlists && playlists.length > 0}
				<ul class="mt-3 max-h-60 overflow-y-auto">
					{#each playlists as p (p.id)}
						<li>
							<button type="button" disabled={busy} class="flex w-full justify-between rounded px-2 py-1.5 text-left text-sm text-neutral-100 hover:bg-white/5 disabled:opacity-50" onclick={() => add(p)}>
								<span class="truncate">{p.name}</span><span class="text-xs text-neutral-500">{p.track_count}</span>
							</button>
						</li>
					{/each}
				</ul>
			{/if}
			<form class="mt-4 flex gap-2" onsubmit={create}>
				<input class="min-w-0 flex-1 rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold" maxlength="100" placeholder={t('music.new_playlist')} aria-label={t('music.new_playlist')} bind:value={name} />
				<button type="submit" disabled={busy} class="rounded-md bg-gold px-3 py-2 text-sm font-medium text-black disabled:opacity-50">{t('music.create')}</button>
			</form>
			{#if error}<p class="mt-2 text-sm text-red-400" role="alert">{t(error)}</p>{/if}
		{/if}
		<div class="mt-4 text-right"><button type="button" class="text-sm text-neutral-400 hover:text-gold" onclick={onclose}>{t('music.close')}</button></div>
	</div>
</div>
