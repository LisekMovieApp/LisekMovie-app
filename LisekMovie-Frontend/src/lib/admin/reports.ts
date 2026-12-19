// Faza 42: problem reports sent from the apps ("Zgłoś problem",
// `/api/admin/reports` on the backend). Administrators list them, read one
// with its log and picture, mark them seen or resolved, and delete them.
import { buildAuthHeader } from '$lib/auth';
import { assertOk } from './api';

export const REPORT_STATUSES = ['new', 'seen', 'resolved'] as const;
export type ReportStatus = (typeof REPORT_STATUSES)[number];
/** The list filter: one status or every report. */
export type ReportFilter = ReportStatus | 'all';

export interface ReportSummary {
	id: string;
	created_at: string;
	status: ReportStatus;
	/** `playback`, `ui`, `account`, `downloads`, `other`. */
	category: string;
	/** Null when the account was deleted. */
	username: string | null;
	/** `desktop`, `android`, `androidtv`, `ios`, `web`, `api`, `unknown`. */
	app: string | null;
	app_version: string | null;
	platform: string | null;
	/** The first 200 characters. */
	description: string;
	has_screenshot: boolean;
}

export interface Report extends ReportSummary {
	user_id: string | null;
	os_version: string | null;
	device: string | null;
	language: string | null;
	screen: string | null;
	media_id: string | null;
	media_title: string | null;
	server_version: string;
	log: string | null;
	screenshot_type: string | null;
	admin_note: string | null;
}

export const PAGE_SIZE = 50;

/** The list's query string. */
export function reportsQuery(filter: ReportFilter, before?: string, limit = PAGE_SIZE): string {
	const params = new URLSearchParams({ limit: String(limit) });
	if (filter !== 'all') params.set('status', filter);
	if (before) params.set('before', before);
	return params.toString();
}

export async function fetchReports(
	token: string,
	filter: ReportFilter,
	before?: string
): Promise<ReportSummary[]> {
	const response = await fetch(`/api/admin/reports?${reportsQuery(filter, before)}`, {
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
	return (await response.json()) as ReportSummary[];
}

export async function countReports(token: string, filter: ReportFilter = 'new'): Promise<number> {
	const query = filter === 'all' ? '' : `?status=${filter}`;
	const response = await fetch(`/api/admin/reports/count${query}`, {
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
	return ((await response.json()) as { count: number }).count;
}

export async function fetchReport(token: string, id: string): Promise<Report> {
	const response = await fetch(`/api/admin/reports/${encodeURIComponent(id)}`, {
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
	return (await response.json()) as Report;
}

/** The picture as an object URL (an <img> cannot send the session header). */
export async function fetchReportScreenshot(token: string, id: string): Promise<string> {
	const response = await fetch(`/api/admin/reports/${encodeURIComponent(id)}/screenshot`, {
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
	return URL.createObjectURL(await response.blob());
}

export async function updateReport(
	token: string,
	id: string,
	change: { status?: ReportStatus; admin_note?: string }
): Promise<void> {
	const response = await fetch(`/api/admin/reports/${encodeURIComponent(id)}`, {
		method: 'PATCH',
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify(change)
	});
	await assertOk(response);
}

export async function deleteReport(token: string, id: string): Promise<void> {
	const response = await fetch(`/api/admin/reports/${encodeURIComponent(id)}`, {
		method: 'DELETE',
		headers: buildAuthHeader(token)
	});
	await assertOk(response);
}

/** The first non-empty line of a description. */
export function firstLine(text: string): string {
	return (
		text
			.split(/\r?\n/)
			.map((line) => line.trim())
			.find((line) => line.length > 0) ?? ''
	);
}

/** "desktop 0.4.4" / "android" / "" (no app known). */
export function appWithVersion(report: Pick<ReportSummary, 'app' | 'app_version'>): string {
	return [report.app, report.app_version].filter((part) => part && part !== 'unknown').join(' ');
}

/** The whole report as plain text, for "Copy" (to paste into an issue). */
export function reportAsText(report: Report): string {
	const lines = [
		`Report ${report.id}`,
		`Date: ${report.created_at}`,
		`User: ${report.username ?? '-'}`,
		`Category: ${report.category}`,
		`App: ${appWithVersion(report) || '-'}`,
		`Platform: ${[report.platform, report.os_version].filter(Boolean).join(', ') || '-'}`,
		`Device: ${report.device ?? '-'}`,
		`Language: ${report.language ?? '-'}`,
		`Screen: ${report.screen ?? '-'}`,
		`Media: ${report.media_title ?? report.media_id ?? '-'}`,
		`Server: ${report.server_version}`,
		'',
		report.description
	];
	if (report.log) lines.push('', '--- log ---', report.log);
	return lines.join('\n');
}
