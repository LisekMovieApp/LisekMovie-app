// Faza 33 — a saved position the book does not have (an old CFI, another
// edition): epub.js threw outside its promise ("e.equals is not a
// function") and display() never settled, so the reader stayed empty. The
// reader now checks the CFI against the spine and, if showing it still
// does not finish, opens the book from the beginning.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, waitFor } from '@testing-library/svelte';
import EpubReader from './EpubReader.svelte';
import { DEFAULT_SETTINGS } from '../api';

const h = vi.hoisted(() => ({ display: vi.fn(), spineGet: vi.fn() }));
vi.mock('epubjs', () => ({
	default: () => ({
		ready: Promise.resolve(),
		loaded: { navigation: Promise.resolve({ toc: [] }) },
		locations: { generate: () => Promise.resolve(), percentageFromCfi: () => 0, length: () => 0 },
		spine: { get: h.spineGet, spineItems: [] },
		renderTo: () => ({ display: h.display, on: () => {}, themes: { register() {}, select() {}, fontSize() {}, override() {} }, annotations: { highlight() {}, remove() {} }, flow() {}, destroy() {} }),
		destroy() {}
	})
}));

beforeEach(() => {
	h.display.mockReset();
	h.spineGet.mockReset();
	vi.stubGlobal('fetch', vi.fn(async () => new Response(new Uint8Array([1]), { status: 200 })));
});

const props = (start: string | null) => ({ url: '/x', token: 't', settings: { ...DEFAULT_SETTINGS }, start, onlocation: vi.fn(), ontoc: vi.fn(), onerror: vi.fn() });

describe('EPUB start position', () => {
	it('a CFI outside the book is not shown; the book opens at the start', async () => {
		h.spineGet.mockReturnValue(null);
		h.display.mockResolvedValue(undefined);
		const p = props('epubcfi(/6/40!/4/2/1:0)');
		render(EpubReader, p);
		await waitFor(() => expect(p.ontoc).toHaveBeenCalled());
		expect(h.display).toHaveBeenCalledTimes(1);
		expect(h.display).toHaveBeenCalledWith();
	});

	it('a display() that never settles falls back to the start', async () => {
		vi.useFakeTimers({ shouldAdvanceTime: true });
		h.spineGet.mockReturnValue({});
		h.display.mockImplementation((target?: string) => (target ? new Promise(() => {}) : Promise.resolve()));
		const p = props('epubcfi(/6/4!/4/2/1:0)');
		render(EpubReader, p);
		await waitFor(() => expect(h.display).toHaveBeenCalledWith('epubcfi(/6/4!/4/2/1:0)'));
		await vi.advanceTimersByTimeAsync(8100);
		await waitFor(() => expect(p.ontoc).toHaveBeenCalled());
		expect(h.display).toHaveBeenLastCalledWith();
		vi.useRealTimers();
	});

	it('a good saved position is shown', async () => {
		h.spineGet.mockReturnValue({});
		h.display.mockResolvedValue(undefined);
		const p = props('epubcfi(/6/4!/4/2/1:0)');
		render(EpubReader, p);
		await waitFor(() => expect(p.ontoc).toHaveBeenCalled());
		expect(h.display).toHaveBeenCalledTimes(1);
		expect(h.display).toHaveBeenCalledWith('epubcfi(/6/4!/4/2/1:0)');
	});
});
