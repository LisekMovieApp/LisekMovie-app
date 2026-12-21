/**
 * Faza 46 — the entries of the "⋮" menu of a detail page, in one place.
 * Each has an id, an icon, a label (i18n), an order and a predicate: who
 * sees it (role), for which kind of item, behind which feature flag. A new
 * entry is one line here; pages only pass their own actions along.
 *
 * "Dodaj do playlisty" is reserved behind the `playlists` flag (off until
 * playlists exist): it is never shown as a dead entry.
 */
import type { IconName } from '$lib/components/Icon.svelte';

export type ItemKind = 'movie' | 'concert' | 'series' | 'season' | 'episode';

export interface MenuContext {
	isAdmin: boolean;
	kind: ItemKind;
	/** Feature flags (e.g. from `/api/client/hello`, or local switches). */
	features: ReadonlySet<string>;
}

export interface RegistryEntry {
	id: 'remove' | 'reupload' | 'add_to_playlist';
	icon: IconName;
	labelKey: string;
	order: number;
	danger?: boolean;
	visible: (ctx: MenuContext) => boolean;
}

const FILE_KINDS: ItemKind[] = ['movie', 'concert', 'series', 'season', 'episode'];

export const REGISTRY: readonly RegistryEntry[] = [
	{
		id: 'add_to_playlist',
		icon: 'list_plus',
		labelKey: 'files.menu.add_to_playlist',
		order: 10,
		visible: (ctx) => ctx.features.has('playlists') && ctx.kind !== 'season'
	},
	{
		id: 'reupload',
		icon: 'upload',
		labelKey: 'files.menu.reupload',
		order: 80,
		visible: (ctx) => ctx.isAdmin && FILE_KINDS.includes(ctx.kind)
	},
	{
		id: 'remove',
		icon: 'trash',
		labelKey: 'files.menu.remove',
		order: 90,
		danger: true,
		visible: (ctx) => ctx.isAdmin && FILE_KINDS.includes(ctx.kind)
	}
];

/** The registry entries this user sees for this item, in order. */
export function entriesFor(ctx: MenuContext): RegistryEntry[] {
	return REGISTRY.filter((e) => e.visible(ctx)).sort((a, b) => a.order - b.order);
}

/** Switched-on features of the web app that the server does not announce. */
export const LOCAL_FEATURES: ReadonlySet<string> = new Set<string>();
