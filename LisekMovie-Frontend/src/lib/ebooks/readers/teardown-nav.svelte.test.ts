// Faza 32 — leaving a reader for a list page: the old page's teardown
// must not throw, so the new page mounts and loads (what SvelteKit does on
// a client-side navigation). Uses pdf.js / epub.js objects that are broken
// the ways they can be in a browser: no destroy(), a destroy() that throws.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/svelte';
import PageSwitch from '$lib/testing/PageSwitch.svelte';
import ListStub from '$lib/testing/ListStub.svelte';
import PdfReader from './PdfReader.svelte';
import EpubReader from './EpubReader.svelte';
import { DEFAULT_SETTINGS } from '../api';

const h = vi.hoisted(() => ({ getDocument: vi.fn(), ePub: vi.fn() }));
vi.mock('pdfjs-dist', () => ({ GlobalWorkerOptions: { workerSrc: '' }, getDocument: h.getDocument }));
vi.mock('pdfjs-dist/build/pdf.worker.min.mjs?url', () => ({ default: '/worker.mjs' }));
vi.mock('epubjs', () => ({ default: h.ePub }));

const loaded = vi.fn();

beforeEach(() => {
	loaded.mockReset();
	vi.spyOn(console, 'warn').mockImplementation(() => {});
	vi.stubGlobal('fetch', vi.fn(async () => new Response(new Uint8Array([1, 2, 3]), { status: 200 })));
	vi.stubGlobal('IntersectionObserver', class { observe() {} disconnect() {} });
	HTMLCanvasElement.prototype.getContext = vi.fn(() => ({}) as CanvasRenderingContext2D) as never;
	// pdf.js 6.5: the document has no destroy(); the loading task's throws here.
	h.getDocument.mockImplementation(() => ({
		promise: Promise.resolve({
			numPages: 1,
			getPage: async () => ({ getViewport: () => ({ width: 1, height: 1 }), render: () => ({ promise: Promise.resolve() }), getTextContent: async () => ({ items: [] }) }),
			getOutline: async () => null,
			getPageIndex: async () => 0,
			getDestination: async () => null
		}),
		destroy: () => {
			throw new Error('worker already gone');
		}
	}));
	// epub.js: the rendition's destroy throws, the book has none.
	h.ePub.mockImplementation(() => ({
		ready: Promise.resolve(),
		loaded: { navigation: Promise.resolve({ toc: [] }) },
		locations: { generate: () => Promise.resolve(), percentageFromCfi: () => 0, length: () => 0 },
		spine: { spineItems: [] },
		renderTo: () => ({
			display: () => Promise.resolve(),
			on: () => {},
			themes: { register() {}, select() {}, fontSize() {}, override() {} },
			annotations: { highlight() {}, remove() {} },
			flow() {},
			destroy: () => {
				throw new TypeError('this.manager is undefined');
			}
		})
	}));
});

const readerProps = { url: '/api/ebooks/files/f/content', token: 't', settings: { ...DEFAULT_SETTINGS }, start: null, onlocation: () => {}, ontoc: () => {}, onerror: () => {} };

describe('navigation away from a reader', () => {
	for (const [name, reader, ready] of [
		['PDF', PdfReader, () => h.getDocument],
		['EPUB', EpubReader, () => h.ePub]
	] as const) {
		it(`${name}: the next page mounts and loads its list`, async () => {
			const ontoc = vi.fn();
			const view = render(PageSwitch, { show: 'from', from: reader as never, to: ListStub as never, fromProps: { ...readerProps, ontoc }, toProps: { onload: loaded } });
			await waitFor(() => expect(ready()).toHaveBeenCalled());
			await waitFor(() => expect(ontoc).toHaveBeenCalled());
			await view.rerender({ show: 'to' });
			expect(screen.getByTestId('list-page')).toBeTruthy();
			expect(loaded).toHaveBeenCalledOnce();
		});
	}
});
