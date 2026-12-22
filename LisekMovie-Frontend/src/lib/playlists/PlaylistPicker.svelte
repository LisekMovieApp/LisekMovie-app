<!--
  Faza 49 — "Dodaj do playlisty": one of the account's playlists, or a new
  one. A film or an episode shows where it already is; a season or a series
  adds all its episodes.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import { addToPlaylist, createPlaylist, fetchPlaylists, playlistErrorKey, type AddToPlaylist, type Playlist } from './api';

	let { token, add, onclose }: { token: string; add: AddToPlaylist; onclose: () => void } = $props();

	let playlists = $state<Playlist[] | null>(null);
	let name = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);
	const single = $derived((add.scope ?? 'item') === 'item');

	onMount(() => {
		fetchPlaylists(token, single ? add.item_id : undefined)
			.then((found) => (playlists = found))
			.catch((e) => (error = playlistErrorKey(e)));
	});

	async function run(work: () => Promise<{ added: number }>, target: string) {
		if (busy) return;
		busy = true;
		error = null;
		try {
			const { added } = await work();
			showToast('success', () =>
				added > 0 ? t('playlists.added', { count: added, name: target }) : t('playlists.already_there', { name: target })
			);
			onclose();
		} catch (e) {
			error = playlistErrorKey(e);
		} finally {
			busy = false;
		}
	}

	function create() {
		const clean = name.trim();
		if (!clean) {
			error = 'playlists.errors.invalid_playlist_name';
			return;
		}
		void run(() => createPlaylist(token, clean, add), clean);
	}
</script>

<Modal title={t('playlists.add_title')} size="sm" {busy} {onclose} onsubmit={(e) => (e.preventDefault(), create())}>
	{#if playlists === null && !error}
		<div class="flex flex-col gap-2" aria-busy="true">
			{#each { length: 3 } as _, i (i)}<div class="h-10 animate-pulse rounded-md bg-white/5"></div>{/each}
		</div>
	{:else if playlists && playlists.length > 0}
		<ul class="flex flex-col gap-1" data-testid="playlist-choices">
			{#each playlists as p (p.id)}
				<li>
					<button
						type="button"
						disabled={busy || p.contains}
						class="flex w-full items-center gap-3 rounded-md px-3 py-2 text-left text-sm text-neutral-100 hover:bg-white/10 focus-visible:bg-white/10 disabled:opacity-60"
						onclick={() => run(() => addToPlaylist(token, p.id, add), p.name)}
					>
						<Icon name={p.contains ? 'check' : 'list_plus'} class="size-4 shrink-0 text-gold" />
						<span class="min-w-0 flex-1 truncate">{p.name}</span>
						<span class="text-xs text-neutral-500">{t('playlists.items', { count: p.item_count })}</span>
					</button>
				</li>
			{/each}
		</ul>
	{:else if playlists}
		<p class="text-sm text-neutral-400">{t('playlists.none_yet')}</p>
	{/if}
	<label class="mt-4 flex flex-col gap-1 border-t border-white/10 pt-4 text-sm text-neutral-300">
		{t('playlists.new')}
		<input
			class="rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold"
			maxlength="100"
			placeholder={t('playlists.name')}
			bind:value={name}
			data-testid="playlist-name"
		/>
	</label>
	{#if error}<p class="mt-2 text-sm text-red-400" role="alert">{t(error)}</p>{/if}
	{#snippet footer()}
		<div class="flex justify-end gap-2">
		<button type="button" class="rounded-md px-4 py-2 text-sm text-neutral-300 hover:text-white" onclick={onclose}>{t('playlists.cancel')}</button>
		<button type="submit" disabled={busy || !name.trim()} class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black disabled:opacity-50">{t('playlists.create_and_add')}</button>
		</div>
	{/snippet}
</Modal>
