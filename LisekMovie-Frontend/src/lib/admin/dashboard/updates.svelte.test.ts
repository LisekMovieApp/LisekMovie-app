// Faza 45 — the update check in the "Serwer" tile: three separate states,
// details, copying, the button while checking; never "up to date" without a verdict.
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import UpdatesPanel from './UpdatesPanel.svelte';
import { detailsText, targetOf } from './updates';
import type { ServerInfo, UpdateStatus } from './api';
import { getLocale, setLocale } from '$lib/i18n/locale.svelte';

const NOW = '2026-12-21T10:00:00Z';

function info(over: Partial<ServerInfo['build']> = {}): ServerInfo {
	return {
		name: 'Lisek',
		version: '1.0.0-beta',
		commit: null,
		build_date: null,
		api_version: 1,
		uptime_seconds: 10,
		started_at: NOW,
		os: 'linux',
		arch: 'x86_64',
		ffmpeg: null,
		postgres: null,
		timezone: 'UTC',
		bind_address: '0.0.0.0:8080',
		installation: {
			kind: 'source',
			certainty: 'high',
			evidence: ['build_mark'],
			in_container: false,
			systemd: false,
			executable: null,
			prefix: null,
			installed_version: null,
			dev_dri: false,
			dev_nvidia: false,
			can_restart: false
		},
		build: {
			version: '1.0.0-beta',
			commit: '9797c4d1111111111111111111111111111111aa',
			short_commit: '9797c4d',
			branch: 'main',
			commit_date: null,
			dirty: false,
			repo: 'LisekMovieApp/LisekMovie-app',
			distribution: 'source',
			date: NOW,
			commit_url: 'https://github.com/LisekMovieApp/LisekMovie-app/commit/9797c4d',
			...over
		},
		update_settings: { check: true, channel: 'stable', source: 'auto', branch: null, has_token: false },
		update: null
	} as unknown as ServerInfo;
}

function status(over: Partial<UpdateStatus>): UpdateStatus {
	return {
		state: 'unknown',
		reason: null,
		mode: 'commits',
		current: '1.0.0-beta',
		channel: 'stable',
		checked_at: NOW,
		last_success_at: null,
		update_available: false,
		behind_by: null,
		ahead_by: null,
		not_on_branch: false,
		remote: null,
		commits: [],
		compare_url: null,
		latest: null,
		error: null,
		details: {
			repo: 'LisekMovieApp/LisekMovie-app',
			branch: 'main',
			local_commit: '9797c4d1111111111111111111111111111111aa',
			local_branch: 'main',
			remote_commit: null,
			endpoints: [],
			http_status: null,
			rate_limit: null,
			rate_remaining: null,
			rate_reset: null,
			comparison: null,
			install_kind: 'source',
			install_evidence: ['build_mark'],
			token: false,
			not_modified: false,
			throttled: false,
			duration_ms: 120
		},
		...over
	} as UpdateStatus;
}

const remote = {
	sha: 'e4dc5f172ff4da2470a9f6bcfa7fe916773ae2c4',
	short: 'e4dc5f1',
	title: 'Add icons across admin navigation',
	author: 'Lemon',
	date: '2026-12-20T21:00:00Z',
	url: 'https://github.com/x/commit/e4dc5f1'
};

const before = getLocale();
beforeAll(() => setLocale('pl'));
afterAll(() => setLocale(before));
afterEach(() => vi.unstubAllGlobals());

describe('UpdatesPanel', () => {
	it('an update: commits behind the branch, newest changes, how to update', async () => {
		render(UpdatesPanel, {
			info: info(),
			token: 't',
			onstatus: () => {},
			update: status({
				state: 'update_available',
				update_available: true,
				behind_by: 3,
				ahead_by: 0,
				remote,
				commits: [remote, { ...remote, sha: 'b'.repeat(40), short: 'bbbbbbb', title: 'Second' }],
				compare_url: 'https://github.com/x/compare/a...b',
				last_success_at: NOW
			})
		});
		const box = screen.getByTestId('update-state');
		expect(box.dataset.state).toBe('update_available');
		expect(screen.getByTestId('update-summary').textContent).toContain('3 commity za main (e4dc5f1');
		expect(screen.getByTestId('update-commits').textContent).toContain('Add icons across admin navigation');
		expect(box.textContent).not.toContain('Masz najnowszą wersję');
		await fireEvent.click(screen.getByTestId('how-to-update'));
		const commands = screen.getByTestId('update-commands').textContent!;
		expect(commands).toContain('git pull --ff-only origin main');
		expect(commands).toContain('cargo build --release');
	});

	it('up to date only when verified, with the commit and the time', () => {
		render(UpdatesPanel, {
			info: info(),
			token: 't',
			onstatus: () => {},
			update: status({ state: 'up_to_date', behind_by: 0, remote, last_success_at: NOW })
		});
		expect(screen.getByTestId('update-state').dataset.state).toBe('up_to_date');
		expect(screen.getByTestId('update-summary').textContent).toContain('Masz najnowszą wersję: e4dc5f1');
	});

	it.each([
		['unknown_commit', 'Serwer nie zna swojego commita', 'LISEK_GIT_COMMIT'],
		['not_found', 'prywatne', 'ustaw token'],
		['not_on_branch', 'nie pochodzi z gałęzi main', 'wypchnij'],
		['network', 'Brak połączenia', 'api.github.com']
	])('could not check (%s): the reason and what to do, never up to date', (reason, text, hint) => {
		render(UpdatesPanel, {
			info: info(),
			token: 't',
			onstatus: () => {},
			update: status({ reason, error: reason })
		});
		const box = screen.getByTestId('update-state');
		expect(box.dataset.state).toBe('unknown');
		expect(box.textContent).toContain('Nie udało się sprawdzić');
		expect(box.textContent).not.toContain('Masz najnowszą');
		expect(screen.getByTestId('update-summary').textContent).toContain(text);
		expect(screen.getByTestId('update-hint').textContent).toContain(hint);
	});

	it('the rate limit says when it resets', () => {
		render(UpdatesPanel, {
			info: info(),
			token: 't',
			onstatus: () => {},
			update: status({
				reason: 'rate_limited',
				details: { ...status({}).details, http_status: 403, rate_remaining: 0, rate_limit: 60, rate_reset: '2026-12-21T11:30:00Z' }
			})
		});
		expect(screen.getByTestId('update-hint').textContent).toMatch(/Limit wraca o \d\d:\d\d/);
	});

	it('details: what was compared, copied as text without a token', async () => {
		const writeText = vi.fn().mockResolvedValue(undefined);
		vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } });
		const s = status({
			state: 'update_available',
			behind_by: 1,
			remote,
			details: {
				...status({}).details,
				remote_commit: remote.sha,
				comparison: 'ahead',
				http_status: 200,
				rate_remaining: 57,
				rate_limit: 60,
				token: true,
				endpoints: ['https://api.github.com/repos/LisekMovieApp/LisekMovie-app/commits/main']
			}
		});
		render(UpdatesPanel, { info: info(), token: 't', onstatus: () => {}, update: s });
		const details = screen.getByTestId('update-details');
		expect(details.textContent).toContain('/commits/main');
		expect(details.textContent).toContain('zostało 57 z 60');
		await fireEvent.click(screen.getByTestId('copy-details'));
		const text = writeText.mock.calls[0][0] as string;
		expect(text).toContain('local_commit: 9797c4d');
		expect(text).toContain('remote_commit: e4dc5f1');
		expect(text).toContain('GET https://api.github.com/repos/LisekMovieApp/LisekMovie-app/commits/main');
		expect(text).toContain('token: true');
		expect(detailsText(s, info().build)).toBe(text);
	});

	it('the button is disabled while checking and shows the new answer', async () => {
		let resolve!: (r: Response) => void;
		const fetchMock = vi.fn((_url: string) => new Promise<Response>((r) => (resolve = r)));
		vi.stubGlobal('fetch', fetchMock);
		const onstatus = vi.fn();
		render(UpdatesPanel, { info: info(), token: 't', onstatus, update: null });
		const button = screen.getByTestId('check-updates') as HTMLButtonElement;
		await fireEvent.click(button);
		expect(button.disabled).toBe(true);
		expect(fetchMock.mock.calls[0][0]).toContain('/updates/check');
		resolve(new Response(JSON.stringify(status({ state: 'up_to_date' })), { status: 200 }));
		await waitFor(() => expect(button.disabled).toBe(false));
		expect(onstatus).toHaveBeenCalledWith(expect.objectContaining({ state: 'up_to_date' }));
	});

	it('the token is write-only: only "saved" comes back', async () => {
		const fetchMock = vi.fn(async (_url: string, init?: RequestInit) => {
			const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
			return new Response(
				JSON.stringify({ check: true, channel: 'stable', source: 'auto', branch: null, has_token: body.token !== '' }),
				{ status: 200 }
			);
		});
		vi.stubGlobal('fetch', fetchMock);
		render(UpdatesPanel, { info: info(), token: 't', onstatus: () => {}, update: null });
		await fireEvent.input(screen.getByTestId('token-input'), { target: { value: 'ghp_abcdefghijklmnopqrstuvwxyz123456' } });
		await fireEvent.click(screen.getByText('Zapisz token'));
		await waitFor(() => expect(screen.getByTestId('token-state').textContent).toContain('Token zapisany'));
		expect((screen.getByTestId('token-input') as HTMLInputElement).value).toBe('');
		const sent = JSON.parse(String(fetchMock.mock.calls[0][1]?.body)) as Record<string, unknown>;
		expect(sent.token).toBe('ghp_abcdefghijklmnopqrstuvwxyz123456');
	});

	it('targets: the branch for commits, the tag for releases', () => {
		expect(targetOf(status({}))).toEqual({ branch: 'main' });
		expect(
			targetOf(status({ mode: 'releases', latest: { tag: 'v1.1.0', name: '', notes: '', url: '', published_at: null, prerelease: false } }))
		).toEqual({ tag: 'v1.1.0' });
	});
});
