/**
 * Faza 28 — music libraries: artists, albums, tracks, genres, likes and
 * playlists. Streams and covers carry `?token=` because `<audio>` and
 * `<img>` cannot send the header.
 */
import { timedFetch } from '$lib/net/timeout';
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';
import { assertOk } from '$lib/admin/api';
import { imageUrl } from '$lib/media/api';

type Schemas = components['schemas'];
export type Track = Schemas['Track'];
export type Album = Schemas['AlbumRow'];
export type Artist = Schemas['ArtistRow'];
export type Genre = Schemas['GenreRow'];
export type AlbumDetail = Schemas['AlbumDetail'];
export type ArtistDetail = Schemas['ArtistDetail'];
export type Playlist = Schemas['PlaylistRow'];
export type PlaylistDetail = Schemas['PlaylistDetail'];
export type Lyrics = Schemas['Lyrics'];

export const ALBUM_SORTS = ['title', 'artist', 'year', 'recent'] as const;
export type AlbumSort = (typeof ALBUM_SORTS)[number];

async function request<T>(token: string, path: string, init: RequestInit = {}): Promise<T> {
	return timedFetch(
		path,
		{ ...init, cache: 'no-store', headers: { ...buildAuthHeader(token), ...(init.body ? { 'Content-Type': 'application/json' } : {}) } },
		async (response) => {
			await assertOk(response);
			if (response.status === 204) return undefined as T;
			return (await response.json()) as T;
		}
	);
}

function query(params: Record<string, string | number | boolean | null | undefined>): string {
	const q = new URLSearchParams();
	for (const [k, v] of Object.entries(params)) if (v !== null && v !== undefined && v !== '') q.set(k, String(v));
	const s = q.toString();
	return s ? `?${s}` : '';
}

const lib = (id: string) => `/api/music/${encodeURIComponent(id)}`;

export const fetchArtists = (token: string, libraryId: string, q?: string) =>
	request<Artist[]>(token, `${lib(libraryId)}/artists${query({ q })}`);
export const fetchAlbums = (token: string, libraryId: string, opts: { sort?: AlbumSort; genre?: string; q?: string; limit?: number } = {}) =>
	request<Album[]>(token, `${lib(libraryId)}/albums${query(opts)}`);
export const fetchTracks = (token: string, libraryId: string, opts: { q?: string; genre?: string; sort?: string; limit?: number; offset?: number } = {}) =>
	request<Track[]>(token, `${lib(libraryId)}/tracks${query(opts)}`);
export const fetchGenres = (token: string, libraryId: string) => request<Genre[]>(token, `${lib(libraryId)}/genres`);
export const fetchAlbum = (token: string, id: string) => request<AlbumDetail>(token, `/api/music/albums/${encodeURIComponent(id)}`);
export const fetchArtist = (token: string, id: string) => request<ArtistDetail>(token, `/api/music/artists/${encodeURIComponent(id)}`);
export const fetchLyrics = (token: string, trackId: string) => request<Lyrics>(token, `/api/music/tracks/${encodeURIComponent(trackId)}/lyrics`);
export const fetchLiked = (token: string) => request<Track[]>(token, '/api/music/liked');
export const lookupTracks = (token: string, ids: string[]) =>
	request<Track[]>(token, '/api/music/tracks/lookup', { method: 'POST', body: JSON.stringify({ track_ids: ids }) });
export const setLiked = (token: string, trackId: string, liked: boolean) =>
	request<void>(token, `/api/music/tracks/${encodeURIComponent(trackId)}/like`, { method: 'PUT', body: JSON.stringify({ liked }) });

export const fetchPlaylists = (token: string) => request<Playlist[]>(token, '/api/music/playlists');
export const fetchPlaylist = (token: string, id: string) => request<PlaylistDetail>(token, `/api/music/playlists/${encodeURIComponent(id)}`);
export const createPlaylist = (token: string, name: string, trackIds: string[] = []) =>
	request<{ id: string }>(token, '/api/music/playlists', { method: 'POST', body: JSON.stringify({ name, track_ids: trackIds }) });
export const updatePlaylist = (token: string, id: string, changes: { name?: string; track_ids?: string[] }) =>
	request<void>(token, `/api/music/playlists/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify(changes) });
export const addToPlaylist = (token: string, id: string, trackIds: string[]) =>
	request<void>(token, `/api/music/playlists/${encodeURIComponent(id)}/tracks`, { method: 'POST', body: JSON.stringify({ track_ids: trackIds }) });
export const deletePlaylist = (token: string, id: string) =>
	request<void>(token, `/api/music/playlists/${encodeURIComponent(id)}`, { method: 'DELETE' });

export const coverUrl = (albumId: string, token: string) => imageUrl(`/api/music/albums/${albumId}/cover`, token);

export function streamUrl(trackId: string, token: string, start = 0): string {
	const base = `/api/music/tracks/${trackId}/stream${start > 0 ? `?start=${start.toFixed(1)}` : ''}`;
	return imageUrl(base, token);
}

/** 3:05, 1:02:03. */
export function clock(seconds: number | null | undefined): string {
	if (seconds === null || seconds === undefined || !Number.isFinite(seconds) || seconds < 0) return '–:––';
	const s = Math.floor(seconds);
	const h = Math.floor(s / 3600);
	const m = Math.floor((s % 3600) / 60);
	const r = String(s % 60).padStart(2, '0');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${r}` : `${m}:${r}`;
}

/** "1 godz. 5 min" style total for album and playlist headers. */
export function total(seconds: number | null | undefined): { h: number; m: number } {
	const s = Math.max(0, Math.round(seconds ?? 0));
	return { h: Math.floor(s / 3600), m: Math.round((s % 3600) / 60) };
}

/** Tracks grouped by disc, for albums with more than one. */
export function byDisc(tracks: Track[]): { disc: number; tracks: Track[] }[] {
	const groups = new Map<number, Track[]>();
	for (const t of tracks) groups.set(t.disc_number, [...(groups.get(t.disc_number) ?? []), t]);
	return [...groups.entries()].sort((a, b) => a[0] - b[0]).map(([disc, list]) => ({ disc, tracks: list }));
}
