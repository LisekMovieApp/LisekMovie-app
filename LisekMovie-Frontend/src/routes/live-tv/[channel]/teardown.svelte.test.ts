// Faza 32 — leaving live TV while hls.js is in use: a destroy() that
// throws (media already detached) must not break the page teardown, or the
// navigation to the next page stops halfway.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, waitFor } from '@testing-library/svelte';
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

// Faza 32: hls.js whose destroy() throws, as it can when the media is gone.
vi.mock('hls.js', () => {
	class FakeHls {
		static isSupported() {
			return true;
		}
		static Events = { ERROR: 'error' };
		static ErrorTypes = { MEDIA_ERROR: 'media', NETWORK_ERROR: 'network' };
		on() {}
		loadSource() {}
		attachMedia() {}
		startLoad() {}
		destroy() {
			(globalThis as Record<string, unknown>).hlsDestroyed = true;
			throw new Error('media already detached');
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

describe('leaving live TV', () => {
	it('a throwing hls.js destroy does not stop the teardown', async () => {
		vi.spyOn(console, 'warn').mockImplementation(() => {});
		const view = render(LiveTvPage);
		await waitFor(() => expect(playChannel).toHaveBeenCalled());
		await new Promise((resolve) => setTimeout(resolve, 20));
		expect(() => view.unmount()).not.toThrow();
		expect((globalThis as Record<string, unknown>).hlsDestroyed).toBe(true);
	});
});
