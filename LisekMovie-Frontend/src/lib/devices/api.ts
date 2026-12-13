/**
 * Faza 37 — devices, sessions and sign-ins: the account's own list
 * (settings), the administrator's view of an account, the sign-in log,
 * device codes ("/link") and the client settings.
 */
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';

export type DeviceEntry = components['schemas']['DeviceEntry'];
export type SessionEntry = components['schemas']['SessionEntry'];
export type LoginEntry = components['schemas']['LoginEntry'];
export type LoginDay = components['schemas']['LoginDay'];
export type MyDevices = components['schemas']['MyDevicesResponse'];
export type AdminDevices = components['schemas']['AdminDevicesResponse'];
export type LoginsResponse = components['schemas']['LoginsResponse'];
export type DeviceCodeInfo = components['schemas']['DeviceCodeInfo'];
export type ClientSettings = components['schemas']['ClientSettings'];

/** A failed call: the server's `error_code` (and `retry_after`, seconds). */
export class DevicesError extends Error {
	constructor(
		public code: string,
		public status: number,
		public retryAfter: number | null = null
	) {
		super(code);
	}
}

async function call<T>(token: string, path: string, method = 'GET', body?: unknown): Promise<T> {
	let response: Response;
	try {
		response = await fetch(path, {
			method,
			cache: 'no-store',
			headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
			...(body === undefined ? {} : { body: JSON.stringify(body) })
		});
	} catch {
		throw new DevicesError('network_error', 0);
	}
	if (response.status === 204) return undefined as T;
	const data = await response.json().catch(() => null);
	if (!response.ok) {
		throw new DevicesError(data?.error_code ?? 'internal_error', response.status, data?.retry_after ?? null);
	}
	return data as T;
}

const seg = encodeURIComponent;

export const myDevices = (token: string) => call<MyDevices>(token, '/api/auth/devices');
export const renameDevice = (token: string, id: string, name: string) =>
	call<void>(token, `/api/auth/devices/${seg(id)}`, 'PUT', { name });
export const signOutDevice = (token: string, id: string) =>
	call<{ sessions: number }>(token, `/api/auth/devices/${seg(id)}`, 'DELETE');
export const signOutSession = (token: string, id: string) =>
	call<{ sessions: number }>(token, `/api/auth/sessions/${seg(id)}`, 'DELETE');
export const signOutOthers = (token: string) =>
	call<{ sessions: number }>(token, '/api/auth/sessions/revoke-others', 'POST');

export const adminUserDevices = (token: string, userId: string) =>
	call<AdminDevices>(token, `/api/admin/users/${seg(userId)}/devices`);
export const blockDevice = (token: string, id: string, blocked: boolean) =>
	call<void>(token, `/api/admin/devices/${seg(id)}/blocked`, 'PUT', { blocked });
export const adminSignOutDevice = (token: string, id: string) =>
	call<{ sessions: number }>(token, `/api/admin/devices/${seg(id)}/sessions`, 'DELETE');
export const adminSignOutSession = (token: string, id: string) =>
	call<{ sessions: number }>(token, `/api/admin/sessions/${seg(id)}`, 'DELETE');

export const lookupCode = (token: string, code: string) =>
	call<DeviceCodeInfo>(token, `/api/auth/device/lookup?code=${seg(code)}`);
export const decideCode = (token: string, code: string, approve: boolean) =>
	call<void>(token, '/api/auth/device/approve', 'POST', { code, approve });

export const clientSettings = (token: string) =>
	call<ClientSettings>(token, '/api/admin/clients/settings');
export const saveClientSettings = (token: string, settings: Omit<ClientSettings, 'server_id'>) =>
	call<ClientSettings>(token, '/api/admin/clients/settings', 'PUT', settings);

export interface LoginQuery {
	from?: string;
	to?: string;
	users?: string[];
	apps?: string[];
	result?: '' | 'success' | 'failure';
	limit?: number;
	before?: number;
}

/** The query string of the sign-in log (also its CSV download). */
export function loginSearch(q: LoginQuery, format?: 'csv'): string {
	const out: string[] = [];
	const add = (k: string, v: string | number | undefined) => {
		if (v !== undefined && v !== '') out.push(`${k}=${encodeURIComponent(String(v))}`);
	};
	add('from', q.from);
	add('to', q.to);
	if (q.users?.length) add('users', q.users.join(','));
	if (q.apps?.length) add('apps', q.apps.join(','));
	add('result', q.result);
	add('limit', q.limit);
	add('before', q.before);
	add('format', format);
	return out.join('&');
}

export const logins = (token: string, q: LoginQuery) =>
	call<LoginsResponse>(token, `/api/admin/logins?${loginSearch(q)}`);
export const adminSignOutUser = (token: string, userId: string) =>
	call<{ sessions: number }>(token, `/api/admin/users/${seg(userId)}/sessions`, 'DELETE');

/** The sign-in log as a CSV file (the same filters). */
export async function loginsCsv(token: string, q: LoginQuery): Promise<Blob> {
	const response = await fetch(`/api/admin/logins?${loginSearch({ ...q, limit: undefined, before: undefined }, 'csv')}`, {
		headers: buildAuthHeader(token)
	});
	if (!response.ok) throw new DevicesError('internal_error', response.status);
	return response.blob();
}

/** `from`/`to` (RFC 3339) of a statistics range: a preset or own dates. */
export function rangeBounds(range: string, from: string, to: string, now = new Date()): { from?: string; to?: string } {
	if (range === '' && from && to) {
		const end = new Date(`${to}T00:00:00`);
		end.setDate(end.getDate() + 1);
		return { from: new Date(`${from}T00:00:00`).toISOString(), to: end.toISOString() };
	}
	const days = ({ today: 1, '7d': 7, '30d': 30, '90d': 90, '365d': 365 } as Record<string, number>)[range || '30d'] ?? 30;
	const start = new Date(now);
	start.setHours(0, 0, 0, 0);
	start.setDate(start.getDate() - (days - 1));
	return { from: start.toISOString() };
}
