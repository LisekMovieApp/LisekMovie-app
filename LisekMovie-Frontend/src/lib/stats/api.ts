/**
 * Faza 35 — requests of the statistics page (`/api/admin/analytics/*`),
 * each under a time limit so a slow query shows an error with "try
 * again" instead of an endless skeleton.
 */
import type { components } from '$lib/api/schema';
import { buildAuthHeader } from '$lib/auth';
import { avatarSrc } from '$lib/users/profile';
import { withTimeout } from '$lib/net/timeout';

type S = components['schemas'];
export type OverviewResponse = S['OverviewResponse'];
export type ContentResponse = S['ContentResponse'];
export type UsersResponse = S['UsersResponse'];
export type DevicesResponse = S['DevicesResponse'];
export type AppsResponse = S['AppsResponse'];
export type TvResponse = S['TvResponse'];
export type LibraryStatsResponse = S['LibraryStatsResponse'];
export type ServerResponse = S['ServerResponse'];
export type OptionsResponse = S['OptionsResponse'];
export type LiveRow = S['LiveRow'];
export type Alert = S['Alert'];
export type Ranked = S['Ranked'];
export type ItemDetail = S['ItemDetail'];
export type UserDetail = S['UserDetail'];
export type UserActivity = S['UserActivity'];
export type Breakdown = S['Breakdown'];
export type Point = S['Point'];
export type HeatCell = S['HeatCell'];
export type SavedView = S['SavedView'];
export type StatsSettings = S['StatsSettings'];
export type Category = S['Category'];
export type LibraryRow = S['LibraryRow'];

export const STATS_TIMEOUT_MS = 30_000;

export class StatsError extends Error {
	constructor(
		readonly status: number,
		readonly code: string | null
	) {
		super(code ?? `status_${status}`);
	}
}

async function request<T>(token: string, path: string, init: RequestInit = {}): Promise<T> {
	return withTimeout(async (signal) => {
		const response = await fetch(path, {
			...init,
			signal,
			headers: {
				...buildAuthHeader(token),
				...(init.body ? { 'Content-Type': 'application/json' } : {})
			}
		});
		if (!response.ok) {
			const code = await response
				.json()
				.then((d: { error_code?: string }) => d.error_code ?? null)
				.catch(() => null);
			throw new StatsError(response.status, code);
		}
		return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
	}, STATS_TIMEOUT_MS);
}

export const statsGet = <T>(token: string, section: string, query = ''): Promise<T> =>
	request<T>(token, `/api/admin/analytics/${section}${query ? `?${query}` : ''}`);

export const fetchOptions = (token: string) => statsGet<OptionsResponse>(token, 'options');
export const fetchLive = (token: string) => statsGet<LiveRow[]>(token, 'live');
export const fetchAlerts = (token: string) => statsGet<Alert[]>(token, 'alerts');
export const fetchItem = (token: string, query: string, category: string, id: string) =>
	statsGet<ItemDetail>(
		token,
		'item',
		`${query}&category=${encodeURIComponent(category)}&id=${encodeURIComponent(id)}`
	);
export const fetchUser = (token: string, query: string, id: string) =>
	statsGet<UserDetail>(token, `users/${encodeURIComponent(id)}`, query);

export const fetchViews = (token: string) => statsGet<SavedView[]>(token, 'views');
export const saveView = (token: string, name: string, query: string) =>
	request<SavedView>(token, '/api/admin/analytics/views', {
		method: 'POST',
		body: JSON.stringify({ name, query })
	});
export const deleteView = (token: string, id: string) =>
	request<void>(token, `/api/admin/analytics/views/${encodeURIComponent(id)}`, {
		method: 'DELETE'
	});
export const saveSettings = (
	token: string,
	settings: { timezone: string | null; anonymize: boolean; retention_days: number | null }
) =>
	request<StatsSettings>(token, '/api/admin/analytics/settings', {
		method: 'PUT',
		body: JSON.stringify(settings)
	});

/** The export file URL (the session token rides in the request headers, so it is fetched, not linked). */
export async function downloadExport(
	token: string,
	query: string,
	section: string,
	format: 'csv' | 'json'
): Promise<void> {
	const blob = await withTimeout(async (signal) => {
		const response = await fetch(
			`/api/admin/analytics/export?${query}&section=${encodeURIComponent(section)}&format=${format}`,
			{
				signal,
				headers: buildAuthHeader(token)
			}
		);
		if (!response.ok) throw new StatsError(response.status, null);
		return response.blob();
	}, 60_000);
	saveBlob(blob, `lisek-stats-${section}-${new Date().toISOString().slice(0, 10)}.${format}`);
}

export function saveBlob(blob: Blob, name: string) {
	const url = URL.createObjectURL(blob);
	const link = document.createElement('a');
	link.href = url;
	link.download = name;
	document.body.append(link);
	link.click();
	link.remove();
	setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** Avatar URL of an account (`null` without one or when anonymised). */
export function avatarUrl(
	userId: string,
	version: number | null | undefined,
	token: string | null
): string | null {
	if (version === null || version === undefined) return null;
	return avatarSrc(`/api/users/${userId}/avatar?v=${version}`, token);
}

/** A picture of the API (poster, cover, logo) with the session token. */
export function imageUrl(path: string | null | undefined, token: string | null): string | null {
	return path ? avatarSrc(path, token) : null;
}
