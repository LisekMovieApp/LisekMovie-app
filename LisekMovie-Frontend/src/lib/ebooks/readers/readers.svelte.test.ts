// Faza 31 — the readers load their file with fetch and render it inside
// the app, the same in every browser. Before the fix the PDF reader gave
// pdf.js the file URL (its own range requests), and errors from the server
// all ended as "load_failed".
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, waitFor } from '@testing-library/svelte';
import PdfReader from './PdfReader.svelte';
import { bookErrorCode, BookLoadError, fetchBook } from './types';
import { DEFAULT_SETTINGS } from '../api';

const { getDocument } = vi.hoisted(() => ({ getDocument: vi.fn() }));
vi.mock('pdfjs-dist', () => ({ GlobalWorkerOptions: { workerSrc: '' }, getDocument }));
vi.mock('pdfjs-dist/build/pdf.worker.min.mjs?url', () => ({ default: '/worker.mjs' }));

const PDF = new TextEncoder().encode('%PDF-1.4\n%%EOF\n');

beforeEach(() => {
	getDocument.mockReset();
	getDocument.mockReturnValue({
		promise: Promise.resolve({
			numPages: 1,
			getPage: async () => ({
				getViewport: () => ({ width: 10, height: 10 }),
				render: () => ({ promise: Promise.resolve() }),
				getTextContent: async () => ({ items: [] })
			}),
			getOutline: async () => null,
			getPageIndex: async () => 0,
			getDestination: async () => null,
			destroy: async () => {}
		})
	});
	vi.stubGlobal(
		'fetch',
		vi.fn(async () => new Response(PDF, { status: 200, headers: { 'Content-Type': 'application/pdf' } }))
	);
	vi.stubGlobal(
		'IntersectionObserver',
		class {
			observe() {}
			disconnect() {}
		}
	);
	HTMLCanvasElement.prototype.getContext = vi.fn(() => null) as never;
});

function props(onerror = vi.fn()) {
	return {
		url: '/api/ebooks/files/f1/content?token=t',
		token: 't',
		settings: { ...DEFAULT_SETTINGS },
		start: null,
		onlocation: vi.fn(),
		ontoc: vi.fn(),
		onerror
	};
}

describe('PDF reader', () => {
	it('fetches the bytes itself and hands pdf.js data, never the URL', async () => {
		const p = props();
		render(PdfReader, p);
		await waitFor(() => expect(getDocument).toHaveBeenCalledTimes(1));
		const [options] = getDocument.mock.calls[0] as [Record<string, unknown>];
		expect(options.url).toBeUndefined();
		expect(options.data).toBeInstanceOf(Uint8Array);
		expect((options.data as Uint8Array).byteLength).toBe(PDF.byteLength);
		expect(fetch).toHaveBeenCalledWith('/api/ebooks/files/f1/content?token=t', expect.objectContaining({ credentials: 'same-origin' }));
		await waitFor(() => expect(p.onlocation).toHaveBeenCalled());
		expect(p.onerror).not.toHaveBeenCalled();
	});

	it('a server error is shown with its own message', async () => {
		vi.stubGlobal('fetch', vi.fn(async () => new Response('{}', { status: 501 })));
		const onerror = vi.fn();
		render(PdfReader, props(onerror));
		await waitFor(() => expect(onerror).toHaveBeenCalledWith('converter_missing'));
		expect(getDocument).not.toHaveBeenCalled();
	});
});

describe('fetchBook', () => {
	it('maps server answers to reader messages', () => {
		expect(bookErrorCode(501)).toBe('converter_missing');
		expect(bookErrorCode(415)).toBe('not_readable');
		expect(bookErrorCode(413)).toBe('file_too_large');
		expect(bookErrorCode(422)).toBe('bad_book');
		expect(bookErrorCode(404)).toBe('load_failed');
	});

	it('a network failure is a load error, not an exception of its own', async () => {
		vi.stubGlobal('fetch', vi.fn(async () => Promise.reject(new TypeError('offline'))));
		await expect(fetchBook('/x', {}, 'text')).rejects.toEqual(new BookLoadError('load_failed'));
	});

	it('returns text or bytes', async () => {
		vi.stubGlobal('fetch', vi.fn(async () => new Response('Zażółć')));
		expect(await fetchBook('/x', {}, 'text')).toBe('Zażółć');
		vi.stubGlobal('fetch', vi.fn(async () => new Response(PDF)));
		expect((await fetchBook('/x', {}, 'buffer')).byteLength).toBe(PDF.byteLength);
	});
});
