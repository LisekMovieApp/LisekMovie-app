// Faza 43 — the main panel's cards and the remote message overlay.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import OnlineTile from './OnlineTile.svelte';
import ErrorsTile from './ErrorsTile.svelte';
import RemoteMessage from '$lib/remote/RemoteMessage.svelte';
import { Poll } from './poll.svelte';
import type { ErrorsResponse, SessionsResponse } from './api';

const NOW = new Date().toISOString();

function card(over: Record<string, unknown>) {
	return {
		session_id: '11111111-1111-4111-8111-111111111111',
		user_id: '22222222-2222-4222-8222-222222222222',
		username: 'ala',
		avatar_version: null,
		app: 'web',
		platform: 'linux',
		client: 'web',
		app_version: '1.0',
		device_id: null,
		device_name: 'Firefox',
		ip: '192.168.1.5',
		ip_local: true,
		created_at: NOW,
		last_seen_at: NOW,
		kind: 'movie',
		subject_id: '33333333-3333-4333-8333-333333333333',
		title: 'Film',
		subtitle: null,
		image: null,
		position_seconds: 600,
		duration_seconds: 6000,
		paused: false,
		play_method: 'transcode',
		transcode_reasons: ['video_codec'],
		bitrate_kbps: 8000,
		source_height: 1080,
		activity_started_at: NOW,
		heartbeat_at: NOW,
		game_key: null,
		online: true,
		connected: true,
		commands: ['pause', 'resume', 'message'],
		ip_short: null,
		...over
	};
}

function poll<T>(data: T) {
	const p = new Poll<T>(() => Promise.resolve(data), null);
	p.data = data;
	p.loading = false;
	return p;
}

afterEach(() => vi.unstubAllGlobals());

describe('OnlineTile', () => {
	it('shows what a session does, greys out what the app cannot do, and shows the answer', async () => {
		const sessions = {
			sessions: [
				card({}),
				card({
					session_id: '44444444-4444-4444-8444-444444444444',
					username: 'stary',
					commands: [],
					kind: null,
					title: null
				})
			],
			online: 2,
			watching: 1,
			transcoding: 1,
			anonymized: false,
			protocol: 1
		} as unknown as SessionsResponse;
		const fetchMock = vi.fn(
			async () =>
				new Response(
					JSON.stringify({
						id: 'x',
						deliveries: [
							{ session_id: sessions.sessions[0].session_id, outcome: 'ok', state: 'paused' }
						]
					}),
					{ status: 200 }
				)
		);
		vi.stubGlobal('fetch', fetchMock);
		render(OnlineTile, {
			props: { poll: poll(sessions), token: 't', collapsed: false, ontoggle: () => {} }
		});

		expect(screen.getByText('2 online · 1 watching · 1 transcoding')).toBeTruthy();
		const cards = screen.getAllByTestId('session-card');
		expect(cards[0].textContent).toContain('Watching the film Film');
		expect(cards[0].textContent).toContain('local network');
		expect(cards[1].textContent).toContain('Browsing');

		// The old app: no pause, with the reason.
		const oldPause = cards[1].querySelector('[data-command="pause"]') as HTMLButtonElement;
		expect(oldPause.disabled).toBe(true);
		expect(oldPause.getAttribute('aria-label')).toContain(
			'This version of the app does not support it'
		);
		// "Stop" was not announced by the new one either.
		expect((cards[0].querySelector('[data-command="stop"]') as HTMLButtonElement).disabled).toBe(
			true
		);

		await fireEvent.click(cards[0].querySelector('[data-command="pause"]') as HTMLButtonElement);
		await waitFor(() =>
			expect(screen.getByTestId('answer').textContent).toContain('Done · paused')
		);
		const body = JSON.parse(
			String((fetchMock.mock.calls[0] as unknown as [string, RequestInit])[1].body)
		);
		expect(body).toEqual({ command: 'pause', session_id: sessions.sessions[0].session_id });
	});

	it('says "no answer from the app" after a timeout', async () => {
		const sessions = {
			sessions: [card({})],
			online: 1,
			watching: 1,
			transcoding: 0,
			anonymized: false,
			protocol: 1
		} as unknown as SessionsResponse;
		vi.stubGlobal(
			'fetch',
			vi.fn(
				async () =>
					new Response(
						JSON.stringify({ id: 'x', deliveries: [{ session_id: 's', outcome: 'timeout' }] }),
						{ status: 200 }
					)
			)
		);
		render(OnlineTile, {
			props: { poll: poll(sessions), token: 't', collapsed: false, ontoggle: () => {} }
		});
		await fireEvent.click(
			screen
				.getByTestId('session-card')
				.querySelector('[data-command="pause"]') as HTMLButtonElement
		);
		await waitFor(() =>
			expect(screen.getByTestId('answer').textContent).toBe('No answer from the app')
		);
	});
});

describe('ErrorsTile', () => {
	it('explains known errors, hides noise, and keeps the tile when empty', () => {
		const errors = {
			groups: [
				{
					key: 'a',
					level: 'error',
					source: 'http',
					target: 'x',
					code: 'http_5xx',
					noise: false,
					message: 'request failed',
					count: 3,
					first_at: NOW,
					last_at: NOW,
					fields: { request_id: 'abc' }
				},
				{
					key: 'b',
					level: 'warn',
					source: 'server',
					target: 'x',
					code: 'missing_image',
					noise: true,
					message: 'no image',
					count: 9,
					first_at: NOW,
					last_at: NOW,
					fields: {}
				}
			],
			summary: { errors_24h: 3, warnings_24h: 9, last_error_at: NOW },
			alerts: {
				failed_logins_24h: 2,
				last_failed_login_at: NOW,
				locked_keys: 0,
				failed_scans_24h: 0,
				empty_channels: []
			},
			unreachable_folders: ['/media/usb'],
			new_errors: 1
		} as unknown as ErrorsResponse;
		render(ErrorsTile, {
			props: {
				poll: poll(errors),
				settings: {},
				onsettings: () => {},
				collapsed: false,
				ontoggle: () => {}
			}
		});
		const list = screen.getByTestId('error-groups');
		expect(list.textContent).toContain('A request ended with a server error');
		expect(list.textContent).toContain('3 times');
		expect(list.textContent).not.toContain('No picture');
		expect(screen.getByTestId('alerts').textContent).toContain('Failed sign-ins in 24 h: 2');
		expect(screen.getByTestId('alerts').textContent).toContain('/media/usb');
	});
});

describe('RemoteMessage', () => {
	it('shows over everything as plain text, pauses a video, and OK closes it', async () => {
		const video = document.createElement('video');
		Object.defineProperty(video, 'paused', { value: false, configurable: true });
		const pause = vi.spyOn(video, 'pause').mockImplementation(() => {});
		document.body.appendChild(video);
		const onclose = vi.fn();
		render(RemoteMessage, {
			props: {
				notice: {
					id: '1',
					title: 'Restart',
					text: '<b>za 5 minut</b>',
					level: 'warning',
					seconds: 0,
					pauseVideo: true
				},
				onclose
			}
		});
		const overlay = screen.getByTestId('remote-message');
		expect(overlay.textContent).toContain('<b>za 5 minut</b>');
		expect(overlay.querySelector('b')).toBeNull();
		expect(pause).toHaveBeenCalled();
		expect(document.activeElement).toBe(screen.getByTestId('remote-message-ok'));
		await fireEvent.click(screen.getByTestId('remote-message-ok'));
		expect(onclose).toHaveBeenCalled();
		video.remove();
	});
});
