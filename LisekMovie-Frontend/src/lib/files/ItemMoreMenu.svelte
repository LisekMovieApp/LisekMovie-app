<!--
  Faza 46 — the one "⋮" of detail pages (film, concert, series, season,
  episode rows): the page's own actions first (watch together, download,
  edit, fix match...), then the entries of the registry (`menu.ts`) this
  user may see: "Re-upload…" and "Usuń…" for administrators, "Dodaj do
  playlisty" for everybody. No entries: no button.

  After a removal: a toast, then the parent view (the library, or the
  series when an episode or a season went).
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import MoreMenu, { type MoreEntry } from '$lib/components/MoreMenu.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import PlaylistPicker from '$lib/playlists/PlaylistPicker.svelte';
	import DeleteItemModal from './DeleteItemModal.svelte';
	import { entriesFor, LOCAL_FEATURES, type ItemKind } from './menu';
	import type { Plan, RemoveOutcome } from './api';

	let {
		itemId,
		kind,
		season = null,
		entries = [],
		compact = false,
		onremoved
	}: {
		itemId: string;
		kind: ItemKind;
		season?: number | null;
		/** The page's own actions (kept, shown first). */
		entries?: MoreEntry[];
		compact?: boolean;
		/** Instead of the default redirect (e.g. a row in a list reloads its list). */
		onremoved?: (outcome: RemoveOutcome) => void;
	} = $props();

	let dialog = $state<null | 'remove' | 'reupload' | 'add_to_playlist'>(null);
	const isAdmin = $derived(!!page.data.user?.is_admin);
	const scope = $derived(kind === 'series' ? 'series' : kind === 'season' ? 'season' : 'item');

	const all = $derived<MoreEntry[]>([
		...entries,
		...entriesFor({ isAdmin, kind, features: LOCAL_FEATURES }).map((e) => ({
			id: e.id,
			labelKey: e.labelKey,
			icon: e.icon,
			danger: e.danger,
			onselect: () => (dialog = e.id)
		}))
	]);

	function done(outcome: RemoveOutcome, plan: Plan) {
		dialog = null;
		const title = plan.title;
		if (outcome.reupload_group) {
			showToast('success', () => t('files.toast.reupload_started', { title }));
		} else {
			showToast('success', () => t('files.toast.removed', { title, count: outcome.removed_items }));
		}
		if (onremoved) {
			onremoved(outcome);
			return;
		}
		const target = outcome.redirect_id;
		if (outcome.redirect_kind === 'series' && target)
			void goto(resolve('/media/[id]', { id: target }), { invalidateAll: true });
		else if (target) void goto(resolve('/library/[id]', { id: target }), { invalidateAll: true });
		else void goto(resolve('/'));
	}
</script>

<MoreMenu entries={all} {compact} />
{#if dialog === 'add_to_playlist'}
	<PlaylistPicker
		token={getSessionCookieClientSide() ?? ''}
		add={{ item_id: itemId, scope, season: scope === 'season' ? season : null }}
		onclose={() => (dialog = null)}
	/>
{:else if dialog}
	<DeleteItemModal
		token={getSessionCookieClientSide() ?? ''}
		{itemId}
		{scope}
		{season}
		reupload={dialog === 'reupload'}
		onclose={() => (dialog = null)}
		ondone={done}
	/>
{/if}
