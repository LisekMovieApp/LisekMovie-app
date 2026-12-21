/**
 * Faza 43 — the main panel's server calls (`/api/admin/dashboard/*`). One
 * call per tile: a tile that fails says so on its own and can try again.
 */
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';
import { AdminApiError, assertOk } from '../api';

type S = components['schemas'];
export type SessionCard = S['SessionCard'];
export type SessionsResponse = S['SessionsResponse'];
export type CommandResponse = S['CommandResponse'];
export type Delivery = S['Delivery'];
export type ServerInfo = S['ServerInfo'];
export type UpdateStatus = S['UpdateStatus'];
export type UpdateSettings = S['UpdateSettings'];
export type UpdateSettingsBody = S['UpdateSettingsBody'];
export type Resources = S['Resources'];
export type Sample = S['ResourceSample'];
export type StorageResponse = S['StorageResponse'];
export type ErrorsResponse = S['ErrorsResponse'];
export type ErrorGroup = S['Group'];
export type ErrorBadge = S['ErrorBadge'];
export type ActivityRow = S['ActivityRow'];
export type Overview = S['Overview'];

/** The panel's own layout and choices, kept on the server per administrator. */
export interface PanelSettings {
	collapsed?: string[];
	hidden_tiles?: string[];
	hidden_errors?: string[];
	refresh_seconds?: number;
	disk_warn?: number;
	disk_critical?: number;
	show_noise?: boolean;
	kiosk?: boolean;
	errors_seen_at?: string;
}

/** What the admin may send (`remote.rs` on the server). */
export interface CommandRequest {
	command: 'pause' | 'resume' | 'stop' | 'seek' | 'goto_home' | 'message' | 'reload';
	session_id?: string;
	user_id?: string;
	all?: boolean;
	seconds?: number;
	title?: string;
	text?: string;
	level?: 'info' | 'warning';
	duration_seconds?: number;
	pause_video?: boolean;
	note?: string;
}

const BASE = '/api/admin/dashboard';

async function call<T>(token: string, path: string, method = 'GET', body?: unknown): Promise<T> {
	const response = await fetch(`${BASE}${path}`, {
		method,
		headers: {
			...buildAuthHeader(token),
			...(body === undefined ? {} : { 'Content-Type': 'application/json' })
		},
		...(body === undefined ? {} : { body: JSON.stringify(body) })
	});
	await assertOk(response);
	return response.status === 202 || response.status === 204
		? (undefined as T)
		: ((await response.json()) as T);
}

export const fetchSessions = (token: string) => call<SessionsResponse>(token, '/sessions');
export const sendCommand = (token: string, request: CommandRequest) =>
	call<CommandResponse>(token, '/command', 'POST', request);
export const fetchServer = (token: string) => call<ServerInfo>(token, '/server');
export const checkUpdates = (token: string) => call<UpdateStatus>(token, '/updates/check', 'POST');
export const saveUpdateSettings = (token: string, s: UpdateSettingsBody) =>
	call<UpdateSettings>(token, '/updates/settings', 'PUT', s);
export const restartServer = (token: string) =>
	call<void>(token, '/restart', 'POST', { confirm: 'restart' });
export const refreshMetadata = (token: string) => call<void>(token, '/refresh-metadata', 'POST');
export const fetchResources = (token: string, since?: string) =>
	call<Resources>(token, `/resources${since ? `?since=${encodeURIComponent(since)}` : ''}`);
export const fetchStorage = (token: string) => call<StorageResponse>(token, '/storage');
export const fetchErrors = (token: string) => call<ErrorsResponse>(token, '/errors');
export const fetchErrorBadge = (token: string) => call<ErrorBadge>(token, '/errors/badge');
export const fetchActivity = (token: string) => call<ActivityRow[]>(token, '/activity');
export const fetchOverview = (token: string) => call<Overview>(token, '/overview');
export const fetchPanelSettings = (token: string) => call<PanelSettings>(token, '/settings');
export const savePanelSettings = (token: string, s: PanelSettings) =>
	call<PanelSettings>(token, '/settings', 'PUT', s);

/** A scan of one library (the existing endpoint). */
export async function scanLibrary(token: string, libraryId: string): Promise<void> {
	const response = await fetch(`/api/admin/libraries/${encodeURIComponent(libraryId)}/scan`, {
		method: 'POST',
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
}

/** Empties the image copies (Faza 41 endpoint). */
export async function clearImageCache(token: string): Promise<void> {
	const response = await fetch('/api/admin/images/cache', {
		method: 'DELETE',
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
}

/** Signs one session out (Faza 37 endpoint). */
export async function signOutSession(token: string, sessionId: string): Promise<void> {
	const response = await fetch(`/api/admin/sessions/${encodeURIComponent(sessionId)}`, {
		method: 'DELETE',
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
}

/** Blocks a device (Faza 37 endpoint). */
export async function blockDevice(token: string, deviceId: string): Promise<void> {
	const response = await fetch(`/api/admin/devices/${encodeURIComponent(deviceId)}/blocked`, {
		method: 'PUT',
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify({ blocked: true })
	});
	await assertOk(response);
}

/** An i18n key for a failed call. */
export function errorKey(error: unknown): string {
	if (error instanceof AdminApiError) {
		if (error.status === 429) return 'dashboard.error.rate_limited';
		if (error.status === 403) return 'dashboard.error.forbidden';
		if (error.status === 404) return 'dashboard.error.gone';
	}
	return 'dashboard.error.load_failed';
}
