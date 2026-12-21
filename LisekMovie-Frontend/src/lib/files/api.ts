/**
 * Faza 46 — file management: removing items (from Lisek, from the disk),
 * re-uploads, missing files. The `/api/admin/files/*` calls are for
 * administrators (the server checks every one); the two `/api/media/*`
 * reads serve every signed-in user.
 */
import { buildAuthHeader } from '$lib/auth';
import type { components } from '$lib/api/schema';
import { AdminApiError, assertOk } from '$lib/admin/api';

type S = components['schemas'];
export type Plan = S['Plan'];
export type PlanRequest = S['PlanRequest'];
export type PlanFile = S['PlanFile'];
export type RemoveMode = S['RemoveMode'];
export type RemoveScope = S['Scope'];
export type RemoveOutcome = S['RemoveOutcome'];
export type ReuploadGroup = S['ReuploadGroup'];
export type MissingResponse = S['MissingResponse'];
export type MissingRow = S['MissingRow'];
export type CheckProgress = S['CheckProgress'];
export type FileSettings = S['FileSettings'];
export type Exclusion = S['Exclusion'];
export type FilesBadge = S['Badge'];
export type ItemFileStatus = S['ItemFileStatus'];
export type FileFlags = S['Flags'];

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
	return response.status === 202 || response.status === 204
		? (undefined as T)
		: ((await response.json()) as T);
}

const ADMIN = '/api/admin/files';

export const fetchPlan = (token: string, req: PlanRequest) =>
	call<Plan>(token, `${ADMIN}/plan`, 'POST', req);
export const removeItems = (
	token: string,
	body: { plan: PlanRequest; plan_id: string; confirm?: string | null; end_sessions?: boolean }
) => call<RemoveOutcome>(token, `${ADMIN}/remove`, 'POST', body);
export const fetchReuploads = (token: string) => call<ReuploadGroup[]>(token, `${ADMIN}/reuploads`);
export const extendReupload = (token: string, group: string, days: number) =>
	call<void>(token, `${ADMIN}/reuploads/${group}/extend`, 'POST', { days });
export const cancelReupload = (token: string, group: string) =>
	call<void>(token, `${ADMIN}/reuploads/${group}`, 'DELETE');
export const fetchMissing = (token: string) => call<MissingResponse>(token, `${ADMIN}/missing`);
export const missingAction = (token: string, action: string, ids: string[]) =>
	call<{ changed: number }>(token, `${ADMIN}/missing/actions`, 'POST', { action, ids });
export const relink = (token: string, missingId: string, candidateId: string) =>
	call<void>(token, `${ADMIN}/relink`, 'POST', {
		missing_id: missingId,
		candidate_id: candidateId
	});
export const startCheck = (token: string, scope: string, id?: string, ids: string[] = []) =>
	call<CheckProgress>(token, `${ADMIN}/check`, 'POST', { scope, id: id ?? null, ids });
export const fetchCheck = (token: string) => call<CheckProgress>(token, `${ADMIN}/check`);
export const cancelCheck = (token: string) => call<void>(token, `${ADMIN}/check`, 'DELETE');
export const fetchFileSettings = (token: string) => call<FileSettings>(token, `${ADMIN}/settings`);
export const saveFileSettings = (token: string, s: FileSettings) =>
	call<FileSettings>(token, `${ADMIN}/settings`, 'PUT', s);
export const fetchExclusions = (token: string) => call<Exclusion[]>(token, `${ADMIN}/exclusions`);
export const deleteExclusion = (token: string, libraryId: string, filePath: string) =>
	call<void>(token, `${ADMIN}/exclusions`, 'DELETE', {
		library_id: libraryId,
		file_path: filePath
	});
export const fetchFilesBadge = (token: string) => call<FilesBadge>(token, `${ADMIN}/badge`);
export const fetchFileStatus = (token: string, id: string) =>
	call<ItemFileStatus>(token, `/api/media/${id}/file-status`);
export const fetchFileFlags = (token: string) => call<FileFlags>(token, '/api/media/file-flags');

/** The server's error code (`plan_stale`, `scan_running`...) as an i18n key. */
export function filesErrorKey(error: unknown): string {
	if (error instanceof AdminApiError && error.code) return `files.error.${error.code}`;
	if (error instanceof AdminApiError && error.status === 403) return 'files.error.forbidden';
	return 'files.error.failed';
}

/** 48,3 GB / 700 MB (decimal, like file managers). */
export function formatBytes(bytes: number, locale = 'pl-PL'): string {
	const units = ['B', 'KB', 'MB', 'GB', 'TB'];
	let value = bytes;
	let unit = 0;
	while (value >= 1000 && unit < units.length - 1) {
		value /= 1000;
		unit += 1;
	}
	const digits = unit === 0 || value >= 100 ? 0 : 1;
	return `${value.toLocaleString(locale, { maximumFractionDigits: digits, minimumFractionDigits: digits })} ${units[unit]}`;
}

/** "5 d 3 h" left until `iso`. */
export function timeLeft(iso: string, now = Date.now()): { days: number; hours: number } {
	const ms = Math.max(0, new Date(iso).getTime() - now);
	const hours = Math.floor(ms / 3_600_000);
	return { days: Math.floor(hours / 24), hours: hours % 24 };
}

/** "S01E02" for an episode row; an empty string otherwise. */
export function episodeCode(
	season: number | null | undefined,
	episode: number | null | undefined
): string {
	if (season == null) return '';
	return `S${String(season).padStart(2, '0')}E${String(episode ?? 0).padStart(2, '0')}`;
}
