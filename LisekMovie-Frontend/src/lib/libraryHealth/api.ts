/**
 * Faza 51 — problems of the libraries: duplicates and their merging,
 * unrecognised titles, missing pictures, unreadable files, odd names.
 * Everything here is for administrators (the server checks every call);
 * `fetchVersions` serves every signed-in user.
 */
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';
import type { IconName } from '$lib/components/Icon.svelte';
import { AdminApiError, assertOk } from '$lib/admin/api';

type S = components['schemas'];
export type HealthOverview = S['LibraryHealthOverview'];
export type HealthIssue = Omit<S['LibraryIssue'], 'details'> & { details: IssueDetails };
export type HealthPage = { issues: HealthIssue[]; total: number };
export type HealthSettings = S['LibraryHealthSettings'];
export type MergeRequest = S['LibraryMergeRequest'];
export type MergePreview = S['MergePreview'];
export type MergeMember = S['MergeMember'];
export type MergeOutcome = S['MergeOutcome'];
export type MergeAllOutcome = S['MergeAllOutcome'];
export type MergeKind = S['MergeKind'];
export type MediaVersion = S['MediaVersion'];
export type MergeLogEntry = S['MergeLogEntry'];

/** One of the entries of a duplicate, as found. */
export interface IssueMember {
	id: string;
	item_id: string | null;
	title: string;
	year?: number | null;
	files: number;
	path: string | null;
	size: number | null;
	height: number | null;
}

/** What a problem says about itself; which fields depends on its kind. */
export interface IssueDetails {
	reasons?: string[];
	members?: IssueMember[];
	paths?: string[];
	path?: string | null;
	season?: number | null;
	episode?: number | null;
	size?: number | null;
	asked_title?: string;
	year?: number | null;
	ids?: Record<string, string>;
	/** Ids in the name that are another production's (`wrong_name_id`). */
	wrong_ids?: Record<string, string>;
	/** What was found (`doubtful_match`), or what a wrong id is of. */
	matched_title?: string | null;
	matched_year?: number | null;
	series?: boolean;
	missing?: (string | number)[];
	reason?: string | null;
	raw?: string | null;
	warnings?: number | null;
}

export type HealthGroup = 'duplicates' | 'unmatched' | 'artwork' | 'read_errors' | 'naming';

export const HEALTH_GROUPS: readonly { id: HealthGroup; icon: IconName }[] = [
	{ id: 'duplicates', icon: 'copy' },
	{ id: 'unmatched', icon: 'help' },
	{ id: 'artwork', icon: 'images' },
	{ id: 'read_errors', icon: 'file_x' },
	{ id: 'naming', icon: 'pencil' }
];

/** What a duplicate of this kind is merged as; `null`: it is not merged. */
export function mergeKindOf(kind: string): MergeKind | null {
	switch (kind) {
		case 'duplicate_series':
			return 'series';
		case 'duplicate_movie':
			return 'movie';
		case 'duplicate_episode':
			return 'episode';
		default:
			return null;
	}
}

async function call<T>(token: string, path: string, method = 'GET', body?: unknown): Promise<T> {
	const response = await fetch(path, {
		method,
		headers: {
			...buildAuthHeader(token),
			...(body === undefined ? {} : { 'Content-Type': 'application/json' })
		},
		...(body === undefined ? {} : { body: JSON.stringify(body) })
	});
	await assertOk(response);
	return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}

const BASE = '/api/admin/library-health';

export const fetchHealth = (token: string) => call<HealthOverview>(token, `${BASE}/summary`);

export interface IssueFilter {
	/** Every group when left out (the hidden ones are one list). */
	group?: HealthGroup;
	status?: 'open' | 'ignored';
	libraryId?: string;
	search?: string;
	limit?: number;
	offset?: number;
}

export function issuesPath(f: IssueFilter): string {
	const q = new URLSearchParams({ status: f.status ?? 'open' });
	if (f.group) q.set('group', f.group);
	if (f.libraryId) q.set('library_id', f.libraryId);
	if (f.search?.trim()) q.set('search', f.search.trim());
	q.set('limit', String(f.limit ?? 50));
	if (f.offset) q.set('offset', String(f.offset));
	return `${BASE}?${q}`;
}

export const fetchIssues = (token: string, f: IssueFilter) =>
	call<HealthPage>(token, issuesPath(f));
export const recheck = (token: string, body: { library_id?: string; item_ids?: string[] } = {}) =>
	call<HealthOverview['check']>(token, `${BASE}/recheck`, 'POST', body);
export const setIgnored = (token: string, ids: string[], ignored: boolean) =>
	call<{ changed: number }>(token, `${BASE}/${ignored ? 'ignore' : 'unignore'}`, 'POST', { ids });
export const previewMerge = (token: string, request: MergeRequest) =>
	call<MergePreview>(token, `${BASE}/merge-preview`, 'POST', request);
export const merge = (token: string, request: MergeRequest, planId: string) =>
	call<MergeOutcome>(token, `${BASE}/merge`, 'POST', { request, plan_id: planId });
export const mergeAll = (
	token: string,
	body: { ids: string[]; second_file: MergeRequest['second_file']; without_backup: boolean }
) => call<MergeAllOutcome>(token, `${BASE}/merge-all`, 'POST', body);
export const splitVersion = (token: string, itemId: string) =>
	call<void>(token, `${BASE}/split/${encodeURIComponent(itemId)}`, 'POST');
export const fetchMergeLog = (token: string) => call<MergeLogEntry[]>(token, `${BASE}/merges`);
export const fetchHealthSettings = (token: string) =>
	call<HealthSettings>(token, `${BASE}/settings`);
export const saveHealthSettings = (token: string, s: HealthSettings) =>
	call<HealthSettings>(token, `${BASE}/settings`, 'PUT', s);
export const fetchVersions = (token: string, itemId: string) =>
	call<MediaVersion[]>(token, `/api/media/${encodeURIComponent(itemId)}/versions`);

const ERRORS = new Set([
	'server_not_ready',
	'check_running',
	'plan_stale',
	'operation_running',
	'scan_running',
	'items_gone',
	'items_mixed',
	'wrong_count',
	'no_backup',
	'backup_failed',
	'not_certain',
	'rate_limited',
	'invalid_request',
	'not_found',
	'internal_error'
]);

export function healthErrorKey(error: unknown): string {
	const code = error instanceof AdminApiError ? error.code : null;
	return `library_health.error.${code && ERRORS.has(code) ? code : 'failed'}`;
}

/** "1080p" of a picture's height; the nearest usual name below 8K. */
export function resolutionLabel(height: number | null | undefined): string {
	if (!height) return '';
	if (height > 1440) return height > 2400 ? '8K' : '4K';
	for (const step of [1440, 1080, 720, 576, 480]) if (height > step * 0.86) return `${step}p`;
	return `${height}p`;
}

/** The part of a path worth showing first: its last folder and the file. */
export function shortPath(path: string): string {
	const parts = path.split(/[\\/]/).filter(Boolean);
	return parts.length > 2 ? `…/${parts.slice(-2).join('/')}` : path;
}
