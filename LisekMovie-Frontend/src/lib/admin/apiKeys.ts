// Faza 25: named API keys for scripts and automations
// (`/api/admin/api-keys` on the backend). A key is shown once, when it is
// created; the list shows names, a short prefix, when each key was made
// and when it was last used.
//
// Faza 52: scopes of the bot API, limits per key (libraries, age, addresses,
// an end date, requests a minute) and requests counted per day.
import { buildAuthHeader } from '$lib/auth';
import { AdminApiError, assertOk } from './api';

export interface KeyLimits {
	/** `null`: every library. */
	libraries: string[] | null;
	max_age_rating: number | null;
	block_unrated: boolean;
	/** Addresses and networks; `null`: anywhere. */
	allowed_ips: string[] | null;
	/** ISO 8601; `null`: never. */
	expires_at: string | null;
	/** Requests a minute; `null`: no limit. */
	rate_limit: number | null;
	show_paths: boolean;
	show_report_authors: boolean;
}

export interface ApiKey {
	id: string;
	name: string;
	/** The key's first characters (`lsk_AbC1`). */
	prefix: string;
	created_at: string;
	last_used_at: string | null;
	/** What the key may do (`KEY_SCOPES`). */
	scopes: string[];
	limits: KeyLimits;
	/** Where it was last used from, shortened. */
	last_ip: string | null;
	requests_24h: number;
	errors_24h: number;
}

export interface UsageDay {
	day: string;
	requests: number;
	errors: number;
}

export const KEY_SCOPES = [
	'media:recent',
	'events:read',
	'libraries:read',
	'warnings:read',
	'reports:read',
	'games:read',
	'stats',
	'iptv'
] as const;

export type KeyScope = (typeof KEY_SCOPES)[number];

export const DEFAULT_LIMITS: KeyLimits = {
	libraries: null,
	max_age_rating: null,
	block_unrated: true,
	allowed_ips: null,
	expires_at: null,
	rate_limit: 60,
	show_paths: false,
	show_report_authors: false
};

/** Ready sets of scopes; "custom" starts empty. */
export const PRESETS: Record<string, readonly KeyScope[]> = {
	bot: ['media:recent', 'events:read', 'games:read'],
	home_assistant: ['libraries:read', 'warnings:read', 'media:recent', 'events:read'],
	stats: ['stats'],
	iptv: ['iptv'],
	custom: []
};

export interface NewApiKey extends ApiKey {
	/** The whole key — shown once. */
	key: string;
}

/** What a key can read (API paths, not translated), by scope. */
export const SCOPE_ENDPOINTS: Record<KeyScope, readonly string[]> = {
	'media:recent': ['GET /api/bot/media/recent', 'GET /api/bot/images/{kind}/{id}'],
	'events:read': ['GET /api/bot/events', 'GET /api/bot/events/stream', 'GET /api/bot/images/{kind}/{id}'],
	'libraries:read': ['GET /api/bot/libraries'],
	'warnings:read': ['GET /api/bot/warnings'],
	'reports:read': ['GET /api/bot/reports'],
	'games:read': ['GET /api/bot/games/leaderboard', 'GET /api/bot/games/records', 'GET /api/bot/games/summary', 'GET /api/bot/games/achievements'],
	stats: ['GET /api/stats/summary?period=daily|weekly'],
	iptv: ['GET /iptv/channels.m3u', 'GET /iptv/epg.xml']
};

/** The header a script sends its key in. */
export const API_KEY_HEADER = 'X-Lisek-Api-Key';

const jsonHeaders = (token: string) => ({ ...buildAuthHeader(token), 'Content-Type': 'application/json' });

export async function fetchApiKeys(token: string): Promise<ApiKey[]> {
	const response = await fetch('/api/admin/api-keys', { headers: buildAuthHeader(token) });
	await assertOk(response);
	return (await response.json()) as ApiKey[];
}

export async function createApiKey(
	token: string,
	name: string,
	scopes: string[] = ['stats'],
	limits: KeyLimits = DEFAULT_LIMITS
): Promise<NewApiKey> {
	const response = await fetch('/api/admin/api-keys', {
		method: 'POST',
		headers: jsonHeaders(token),
		body: JSON.stringify({ name, scopes, limits })
	});
	await assertOk(response);
	return (await response.json()) as NewApiKey;
}

/** Changes a key's name, scopes and limits. The key itself stays the same. */
export async function updateApiKey(token: string, id: string, name: string, scopes: string[], limits: KeyLimits): Promise<void> {
	const response = await fetch(`/api/admin/api-keys/${encodeURIComponent(id)}`, {
		method: 'PUT',
		headers: jsonHeaders(token),
		body: JSON.stringify({ name, scopes, limits })
	});
	await assertOk(response);
}

export async function deleteApiKey(token: string, id: string): Promise<void> {
	const response = await fetch(`/api/admin/api-keys/${encodeURIComponent(id)}`, {
		method: 'DELETE',
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
}

export async function fetchKeyUsage(token: string, id: string, days = 14): Promise<UsageDay[]> {
	const response = await fetch(`/api/admin/api-keys/${encodeURIComponent(id)}/usage?days=${days}`, { headers: buildAuthHeader(token) });
	await assertOk(response);
	return (await response.json()) as UsageDay[];
}

/** A key name as the server accepts it: trimmed, 1–100 characters. */
export function validKeyName(name: string): boolean {
	const value = name.trim();
	return value.length > 0 && [...value].length <= 100;
}

/** "10.0.0.0/8, 192.168.1.5" and lines, as the server takes them. */
export function parseAddresses(text: string): string[] | null {
	const list = text
		.split(/[\s,;]+/)
		.map((v) => v.trim())
		.filter(Boolean);
	return list.length > 0 ? list : null;
}

/** The last moment of a day picked in the form ("2027-01-31"), local time. */
export function endOfDay(day: string): string | null {
	const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
	if (!match) return null;
	return new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]), 23, 59, 59).toISOString();
}

/** The day of a moment for `<input type="date">`, local time. */
export function dayOf(iso: string | null): string {
	if (!iso) return '';
	const d = new Date(iso);
	const two = (n: number) => String(n).padStart(2, '0');
	return Number.isNaN(d.getTime()) ? '' : `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

export function expired(limits: KeyLimits, now = Date.now()): boolean {
	return limits.expires_at !== null && Date.parse(limits.expires_at) <= now;
}

/**
 * Why these scopes and limits do not go together, as a translation key:
 * the IPTV channels are built from every library, and statistics carry no
 * age rating. The server refuses the same.
 */
export function conflict(scopes: readonly string[], limits: KeyLimits): string | null {
	const narrowed = limits.libraries !== null || limits.max_age_rating !== null;
	if (scopes.includes('iptv') && narrowed) return 'api_keys.error.iptv_key_cannot_be_limited';
	if (scopes.includes('stats') && limits.max_age_rating !== null) return 'api_keys.error.stats_key_cannot_have_age_limit';
	return null;
}

/** What makes a key worth a second look before it is handed out (translation keys). */
export function broadReasons(scopes: readonly string[], limits: KeyLimits): string[] {
	const out: string[] = [];
	if (scopes.length >= 5) out.push('api_keys.broad.many_scopes');
	if (limits.show_paths) out.push('api_keys.broad.paths');
	if (limits.show_report_authors && scopes.includes('reports:read')) out.push('api_keys.broad.authors');
	if (scopes.includes('stats')) out.push('api_keys.broad.names');
	if (limits.rate_limit === null && scopes.some((s) => s !== 'iptv')) out.push('api_keys.broad.no_rate');
	return out;
}

const KNOWN_ERRORS = [
	'invalid_key_name',
	'invalid_key_scopes',
	'invalid_key_age',
	'invalid_key_rate',
	'invalid_key_addresses',
	'invalid_key_libraries',
	'iptv_key_cannot_be_limited',
	'stats_key_cannot_have_age_limit',
	'api_key_not_found'
];

/** The message for a failed save, as a translation key. */
export function keyErrorKey(error: unknown): string {
	const code = error instanceof AdminApiError ? error.code : undefined;
	return code && KNOWN_ERRORS.includes(code) ? `api_keys.error.${code}` : 'api_keys.error.failed';
}

/** A ready `curl` line for the first thing a key with these scopes reads. */
export function curlExample(origin: string, key: string, scopes: readonly string[]): string | null {
	const path =
		(scopes.includes('stats') && '/api/stats/summary?period=weekly&format=discord') ||
		(scopes.includes('events:read') && '/api/bot/events') ||
		(scopes.includes('media:recent') && '/api/bot/media/recent?limit=5') ||
		(scopes.includes('libraries:read') && '/api/bot/libraries') ||
		(scopes.includes('warnings:read') && '/api/bot/warnings') ||
		(scopes.includes('reports:read') && '/api/bot/reports?status=new') ||
		(scopes.includes('games:read') && '/api/bot/games/records');
	return path ? `curl -H "${API_KEY_HEADER}: ${key}" "${origin}${path}"` : null;
}
