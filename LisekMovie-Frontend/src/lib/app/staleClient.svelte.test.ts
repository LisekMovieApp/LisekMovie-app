// Faza 47 — a tab older than the server: the browsers' messages, one
// reload with a guard against loops, no reload while busy, the log line
// (stale_client INFO, chunk_load error) and the banner.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/svelte';

const updated = vi.hoisted(() => ({ current: false, check: vi.fn(async () => false) }));
vi.mock('$app/state', () => ({ updated }));

import {
	busyReason,
	chunkUrl,
	holdBusy,
	isChunkLoadError,
	isNetworkError,
	mayReload,
	recoverFromChunkError,
	resetRecovery,
	RELOAD_KEY
} from './staleClient';
import { staleState } from './staleState.svelte';
import UpdateBanner from './UpdateBanner.svelte';
import { resetClientLog } from '$lib/logs/clientLog';

const CHROME = new TypeError('Failed to fetch dynamically imported module: http://10.0.0.250:8096/_app/immutable/nodes/16.DpE7q3t6.js');
const FIREFOX = new TypeError('error loading dynamically imported module: http://h/_app/immutable/nodes/3.x.js');
const SAFARI = new TypeError('Importing a module script failed.');

function memoryStore(): Storage {
	const data = new Map<string, string>();
	return {
		get length() {
			return data.size;
		},
		clear: () => data.clear(),
		getItem: (k) => data.get(k) ?? null,
		key: (i) => [...data.keys()][i] ?? null,
		removeItem: (k) => void data.delete(k),
		setItem: (k, v) => void data.set(k, v)
	};
}

/** A fetch that answers version.json with `versions` in turn (null = no answer) and records log posts. */
function server(versions: (string | null)[]) {
	const logs: { level: string; kind: string; message: string }[] = [];
	let i = 0;
	const fetchImpl = vi.fn(async (url: string, init?: RequestInit) => {
		if (String(url).includes('/api/logs/client')) {
			logs.push(JSON.parse(String(init?.body)));
			return new Response(null, { status: 204 });
		}
		const v = versions[Math.min(i++, versions.length - 1)];
		if (v === null) throw new TypeError('Failed to fetch');
		return new Response(JSON.stringify({ version: v }), { status: 200 });
	}) as unknown as typeof fetch;
	return { fetchImpl, logs };
}

beforeEach(() => {
	resetRecovery();
	resetClientLog();
	updated.current = false;
});
afterEach(() => resetRecovery());

describe('recognising the error', () => {
	it('knows Chrome, Firefox and Safari, and nothing else', () => {
		for (const e of [CHROME, FIREFOX, SAFARI, 'Unable to preload CSS for /_app/immutable/assets/a.css']) expect(isChunkLoadError(e)).toBe(true);
		for (const e of [new Error('x is undefined'), new TypeError('Failed to fetch'), null, 42]) expect(isChunkLoadError(e)).toBe(false);
		expect(isNetworkError(new TypeError('Failed to fetch'))).toBe(true);
		expect(isNetworkError(new TypeError('NetworkError when attempting to fetch resource.'))).toBe(true);
		expect(isNetworkError(CHROME)).toBe(false);
	});

	it('finds the file that failed', () => {
		expect(chunkUrl(CHROME)).toBe('http://10.0.0.250:8096/_app/immutable/nodes/16.DpE7q3t6.js');
		expect(chunkUrl(SAFARI)).toBeNull();
	});
});

describe('one reload, never a loop', () => {
	it('allows one reload per file per minute', () => {
		const store = memoryStore();
		expect(mayReload('/a.js', 1_000, store)).toBe(true);
		expect(mayReload('/a.js', 30_000, store)).toBe(false);
		expect(mayReload('/b.js', 30_000, store)).toBe(true);
		expect(mayReload('/b.js', 100_000, store)).toBe(true);
		expect(JSON.parse(store.getItem(RELOAD_KEY) ?? '{}').resource).toBe('/b.js');
	});
});

describe('recovering', () => {
	it('a stale tab: logs INFO stale_client and opens the target once', async () => {
		const { fetchImpl, logs } = server(['new']);
		const assign = vi.fn();
		const result = await recoverFromChunkError(CHROME, 'http://h/admin/notifications', { fetch: fetchImpl, assign, store: memoryStore(), clientVersion: 'old', doc: document });
		expect(result).toBe('reload');
		expect(assign).toHaveBeenCalledWith('http://h/admin/notifications');
		expect(logs).toHaveLength(1);
		expect(logs[0]).toMatchObject({ level: 'info', kind: 'stale_client' });
		expect(logs[0].message).toContain('client old, server new');
	});

	it('the same version on the server: an error (the file should be there), still one reload', async () => {
		const { fetchImpl, logs } = server(['same']);
		const assign = vi.fn();
		expect(await recoverFromChunkError(FIREFOX, 'http://h/x', { fetch: fetchImpl, assign, store: memoryStore(), clientVersion: 'same', doc: document })).toBe('reload');
		expect(logs[0]).toMatchObject({ level: 'error', kind: 'chunk_load' });
	});

	it('the server is restarting: waits, then reloads when it answers', async () => {
		const { fetchImpl, logs } = server([null, null, 'new']);
		const assign = vi.fn();
		const states: (string | null)[] = [];
		const sleep = vi.fn(async () => void states.push(staleState.mode));
		expect(await recoverFromChunkError(CHROME, 'http://h/y', { fetch: fetchImpl, assign, sleep, now: 0, waitMs: 10_000, stepMs: 1_000, store: memoryStore(), clientVersion: 'old', doc: document })).toBe('reload');
		expect(states[0]).toBe('waiting');
		expect(sleep).toHaveBeenCalledTimes(2);
		expect(logs[0].kind).toBe('stale_client');
	});

	it('a server that never comes back: the banner says it failed', async () => {
		const { fetchImpl } = server([null]);
		const assign = vi.fn();
		expect(await recoverFromChunkError(CHROME, 'http://h/y', { fetch: fetchImpl, assign, sleep: async () => {}, now: 0, waitMs: 3_000, stepMs: 1_000, clientVersion: 'old', doc: document })).toBe('failed');
		expect(assign).not.toHaveBeenCalled();
		expect(staleState.mode).toBe('failed');
	});

	it('a second failure of the same file within a minute: no second reload', async () => {
		const store = memoryStore();
		const { fetchImpl } = server(['new']);
		const assign = vi.fn();
		await recoverFromChunkError(CHROME, 'http://h/z', { fetch: fetchImpl, assign, store, now: 1_000, clientVersion: 'old', doc: document });
		resetRecovery();
		expect(await recoverFromChunkError(CHROME, 'http://h/z', { fetch: fetchImpl, assign, store, now: 20_000, clientVersion: 'old', doc: document })).toBe('failed');
		expect(assign).toHaveBeenCalledTimes(1);
	});

	it('while busy (unsaved changes, a game): the banner waits for a click', async () => {
		const release = holdBusy('unsaved');
		expect(busyReason(document)).toBe('unsaved');
		const { fetchImpl } = server(['new']);
		const assign = vi.fn();
		expect(await recoverFromChunkError(CHROME, 'http://h/s', { fetch: fetchImpl, assign, store: memoryStore(), clientVersion: 'old', doc: document })).toBe('banner');
		expect(assign).not.toHaveBeenCalled();
		expect(staleState.mode).toBe('update');
		release();
		expect(busyReason(document)).toBeNull();
	});

	it('a playing video counts as busy', () => {
		const video = document.createElement('video');
		Object.defineProperty(video, 'paused', { value: false });
		document.body.append(video);
		expect(busyReason(document)).toBe('playing');
		video.remove();
	});

	it('two failures at once start one recovery', async () => {
		const { fetchImpl } = server(['new']);
		const assign = vi.fn();
		const deps = { fetch: fetchImpl, assign, store: memoryStore(), clientVersion: 'old', doc: document };
		const [a, b] = await Promise.all([recoverFromChunkError(CHROME, 'http://h/1', deps), recoverFromChunkError(FIREFOX, 'http://h/1', deps)]);
		expect([a, b].sort()).toEqual(['ignored', 'reload']);
		expect(assign).toHaveBeenCalledTimes(1);
	});
});

describe('the banner', () => {
	it('shows "new version" from SvelteKit’s updated, with a refresh button', () => {
		updated.current = true;
		render(UpdateBanner);
		expect(screen.getByTestId('update-banner').dataset.mode).toBe('update');
		expect(screen.getByTestId('update-refresh')).toBeTruthy();
	});

	it('shows "waiting" without a button while the server restarts', () => {
		staleState.mode = 'waiting';
		render(UpdateBanner);
		expect(screen.getByTestId('update-banner').dataset.mode).toBe('waiting');
		expect(screen.queryByTestId('update-refresh')).toBeNull();
	});

	it('shows nothing when all is current', () => {
		render(UpdateBanner);
		expect(screen.queryByTestId('update-banner')).toBeNull();
	});
});

describe('the target address', () => {
	it('is the page the user asked for, not a redirect on the way', async () => {
		const { notePendingNavigation } = await import('./staleClient');
		notePendingNavigation('http://h/admin/notifications');
		notePendingNavigation('http://h/');
		const { fetchImpl } = server(['new']);
		const assign = vi.fn();
		await recoverFromChunkError(CHROME, 'http://h/', { fetch: fetchImpl, assign, store: memoryStore(), clientVersion: 'old', doc: document });
		expect(assign).toHaveBeenCalledWith('http://h/admin/notifications');
		notePendingNavigation(null);
	});
});
