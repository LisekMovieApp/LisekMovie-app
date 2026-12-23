// Faza 50 — what the metadata plugins deliver beyond what LisekMovie shows
// (`/api/admin/media/{id}/external-metadata`), and which of it may cost a
// request of its own (`/api/admin/extended-metadata`).

import { buildAuthHeader } from '$lib/auth';
import { assertOk } from './api';

export interface ExternalMetadataEntry {
	provider: string;
	provider_name: string;
	kind: string;
	locale: string;
	schema_version: number;
	fetched_at: string;
	expires_at: string;
	payload: unknown;
}

export interface ExtendedCategory {
	kind: string;
	providers: string[];
	enabled: boolean;
}

export async function fetchExternalMetadata(
	token: string,
	itemId: string
): Promise<ExternalMetadataEntry[]> {
	const response = await fetch(`/api/admin/media/${encodeURIComponent(itemId)}/external-metadata`, {
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
	return ((await response.json()) as { items: ExternalMetadataEntry[] }).items;
}

export async function fetchExtendedCategories(token: string): Promise<ExtendedCategory[]> {
	const response = await fetch('/api/admin/extended-metadata', { headers: buildAuthHeader(token) });
	await assertOk(response);
	return ((await response.json()) as { categories: ExtendedCategory[] }).categories;
}

/** `kinds`: the ones to fetch; the rest is switched off. */
export async function saveExtendedCategories(
	token: string,
	kinds: string[]
): Promise<ExtendedCategory[]> {
	const response = await fetch('/api/admin/extended-metadata', {
		method: 'PUT',
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify({ kinds })
	});
	await assertOk(response);
	return ((await response.json()) as { categories: ExtendedCategory[] }).categories;
}

/** Entries by plugin, in the server's order. */
export function byProvider(
	entries: ExternalMetadataEntry[]
): { provider: string; name: string; entries: ExternalMetadataEntry[] }[] {
	const groups: { provider: string; name: string; entries: ExternalMetadataEntry[] }[] = [];
	for (const entry of entries) {
		const group = groups.find((g) => g.provider === entry.provider);
		if (group) group.entries.push(entry);
		else groups.push({ provider: entry.provider, name: entry.provider_name, entries: [entry] });
	}
	return groups;
}

/** Kinds with a name in the translations; a newer server may send others. */
export const KNOWN_KINDS = [
	'airing',
	'characters',
	'companies',
	'content_ratings',
	'external_links',
	'facts',
	'images',
	'ratings',
	'recommendations',
	'relations',
	'staff',
	'streaming_episodes',
	'titles',
	'videos',
	'watch_providers'
];
