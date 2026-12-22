/** Faza 49 — playlists of films and episodes (`/api/playlists`), private. */
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';

export type Playlist = components['schemas']['VideoPlaylist'];
export type PlaylistItem = components['schemas']['VideoPlaylistItem'];
export type PlaylistDetail = components['schemas']['VideoPlaylistDetail'];
export type AddToPlaylist = components['schemas']['AddToPlaylist'];

export class PlaylistError extends Error {}

async function call<T>(token: string, path: string, method = 'GET', body?: unknown): Promise<T> {
	const response = await fetch(`/api/playlists${path}`, {
		method,
		headers: {
			...buildAuthHeader(token),
			...(body === undefined ? {} : { 'Content-Type': 'application/json' })
		},
		body: body === undefined ? undefined : JSON.stringify(body)
	});
	if (!response.ok) {
		const problem = (await response.json().catch(() => null)) as { error_code?: string } | null;
		throw new PlaylistError(problem?.error_code ?? 'internal_error');
	}
	return (response.status === 204 ? undefined : await response.json()) as T;
}

const at = (id: string) => `/${encodeURIComponent(id)}`;

/** `contains`: marks the playlists that already have this item. */
export const fetchPlaylists = (token: string, contains?: string) =>
	call<Playlist[]>(token, contains ? `?contains=${encodeURIComponent(contains)}` : '');
export const fetchPlaylist = (token: string, id: string) => call<PlaylistDetail>(token, at(id));
export const createPlaylist = (token: string, name: string, add?: AddToPlaylist) =>
	call<{ id: string; added: number }>(token, '', 'POST', { name, add });
export const updatePlaylist = (
	token: string,
	id: string,
	change: { name?: string; description?: string; item_ids?: string[] }
) => call<void>(token, at(id), 'PUT', change);
export const deletePlaylist = (token: string, id: string) => call<void>(token, at(id), 'DELETE');
export const addToPlaylist = (token: string, id: string, add: AddToPlaylist) =>
	call<{ id: string; added: number }>(token, `${at(id)}/items`, 'POST', add);

/** The message for a failed call; unknown codes get a general one. */
export function playlistErrorKey(error: unknown): string {
	const known = ['invalid_playlist_name', 'invalid_playlist_description', 'too_many_playlists', 'playlist_not_found', 'media_not_found'];
	const code = error instanceof PlaylistError ? error.message : '';
	return `playlists.errors.${known.includes(code) ? code : 'failed'}`;
}
