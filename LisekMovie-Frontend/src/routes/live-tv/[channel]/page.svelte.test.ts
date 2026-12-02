// Faza 31 — the live TV player's volume. Before the fix the page had only a
// mute button: no slider, no arrow keys, nothing remembered, so a channel
// played at 100% or silent. These tests mount the real page with the
// stream API and hls.js stubbed and check that the slider drives the
// <video>, that the level survives a channel change and a reload, and that
// M / the arrows work.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { flushSync } from 'svelte';
import { render, screen, fireEvent, waitFor } from '@testing-library/svelte';
import LiveTvPage from './+page.svelte';
import { page as mockPage } from '$app/state';

vi.mock('$app/state', async () => {
	const { createMockPageState } = await import('$lib/testing/mockPageState.svelte');
	const { page } = createMockPageState({ channel: 'ch-1' });
	return { page };
});

vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({
	resolve: (route: string, params?: Record<string, string>) =>
		route.replace(/\[(\w+)\]/g, (_match, key: string) => params?.[key] ?? ''),
	base: '',
	assets: ''
}));
vi.mock('$lib/auth', () => ({ getSessionCookieClientSide: () => 'token' }));

vi.mock('hls.js', () => {
	class FakeHls {
		static isSupported() {
			return false;
		}
	}
	return { default: FakeHls };
});

const { playChannel } = vi.hoisted(() => ({ playChannel: vi.fn() }));
vi.mock('$lib/livetv/api', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/livetv/api')>();
	return {
		...actual,
		fetchChannels: vi.fn(async () => [
			{ id: 'ch-1', name: 'Jeden', number: 1, logo_url: null, now: null, next: null },
			{ id: 'ch-2', name: 'Dwa', number: 2, logo_url: null, now: null, next: null }
		]),
		playChannel,
		stopLive: vi.fn(async () => {})
	};
});

const params = mockPage.params as Record<string, string>;

function videoEl(): HTMLVideoElement {
	const element = document.querySelector('video');
	if (!element) throw new Error('no video');
	return element;
}

beforeEach(() => {
	localStorage.clear();
	params.channel = 'ch-1';
	playChannel.mockReset();
	playChannel.mockImplementation(async (_token: string, id: string) => ({
		session_id: `s-${id}`,
		stream_url: `/live/${id}.m3u8`,
		name: id,
		transcoding: false
	}));
	// jsdom has no media playback.
	HTMLMediaElement.prototype.play = vi.fn(async () => {});
	HTMLMediaElement.prototype.pause = vi.fn();
	HTMLMediaElement.prototype.load = vi.fn();
});

describe('live TV volume', () => {
	it('the slider sets the video volume and remembers it', async () => {
		render(LiveTvPage);
		const slider = await screen.findByRole('slider', { name: 'Volume' });
		await fireEvent.input(slider, { target: { value: '0.35' } });
		const video = videoEl();
		expect(video.volume).toBeCloseTo(0.35);
		expect(video.muted).toBe(false);
		await fireEvent(video, new Event('volumechange'));
		expect(JSON.parse(localStorage.getItem('lisek.player') ?? '{}')).toMatchObject({
			volume: 0.35,
			muted: false
		});
	});

	it('a remembered level is applied on load and survives a channel change', async () => {
		localStorage.setItem('lisek.player', JSON.stringify({ volume: 0.4, muted: false }));
		render(LiveTvPage);
		await waitFor(() => expect(playChannel).toHaveBeenCalledWith('token', 'ch-1', false));
		const video = videoEl();
		expect(video.volume).toBeCloseTo(0.4);
		params.channel = 'ch-2';
		flushSync();
		await waitFor(() => expect(playChannel).toHaveBeenCalledWith('token', 'ch-2', false));
		expect(videoEl()).toBe(video);
		expect(video.volume).toBeCloseTo(0.4);
		expect(video.muted).toBe(false);
		expect((screen.getByRole('slider', { name: 'Volume' }) as HTMLInputElement).value).toBe('0.4');
	});

	it('M mutes and unmutes, the arrows change the level', async () => {
		localStorage.setItem('lisek.player', JSON.stringify({ volume: 0.5, muted: false }));
		render(LiveTvPage);
		await screen.findByRole('slider', { name: 'Volume' });
		const video = videoEl();
		await fireEvent.keyDown(window, { key: 'm' });
		expect(video.muted).toBe(true);
		await fireEvent.keyDown(window, { key: 'm' });
		expect(video.muted).toBe(false);
		expect(video.volume).toBeCloseTo(0.5);
		await fireEvent.keyDown(window, { key: 'ArrowUp' });
		expect(video.volume).toBeCloseTo(0.6);
		await fireEvent.keyDown(window, { key: 'ArrowDown' });
		await fireEvent.keyDown(window, { key: 'ArrowDown' });
		expect(video.volume).toBeCloseTo(0.4);
		expect(screen.getByTestId('volume-osd').textContent).toContain('40%');
	});

	it('a muted level from storage stays muted, the button unmutes', async () => {
		localStorage.setItem('lisek.player', JSON.stringify({ volume: 0.7, muted: true }));
		render(LiveTvPage);
		const button = await screen.findByRole('button', { name: 'Unmute' });
		const video = videoEl();
		expect(video.muted).toBe(true);
		await fireEvent.click(button);
		expect(video.muted).toBe(false);
		expect(video.volume).toBeCloseTo(0.7);
	});
});
