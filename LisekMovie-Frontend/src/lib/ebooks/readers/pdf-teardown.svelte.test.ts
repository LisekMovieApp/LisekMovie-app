// Faza 32 — the HAR bug: leaving the PDF reader threw
// "TypeError: i?.destroy is not a function" from the component's teardown
// and the navigation to the next page never finished. pdf.js 6 has no
// `PDFDocumentProxy.destroy()` any more (only the loading task has one);
// the reader called it on the document. These mocks have the real shape:
// the document has no destroy, the loading task does, a render task can be
// cancelled. Unmounting at any moment must not throw and must stop pdf.js.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, waitFor } from '@testing-library/svelte';
import { tick } from 'svelte';
import PdfReader from './PdfReader.svelte';
import { DEFAULT_SETTINGS } from '../api';

const h = vi.hoisted(() => {
	const state = {
		loadingDestroy: vi.fn(async () => {}),
		renderCancel: vi.fn(),
		resolveDoc: null as null | ((doc: unknown) => void),
		resolveRender: null as null | (() => void),
		getDocument: vi.fn()
	};
	return state;
});
vi.mock('pdfjs-dist', () => ({ GlobalWorkerOptions: { workerSrc: '' }, getDocument: h.getDocument }));
vi.mock('pdfjs-dist/build/pdf.worker.min.mjs?url', () => ({ default: '/worker.mjs' }));

/** A PDFDocumentProxy as pdf.js 6.5 has it: cleanup(), no destroy(). */
function documentProxy() {
	return {
		numPages: 3,
		getPage: async () => ({
			getViewport: () => ({ width: 10, height: 10 }),
			render: () => ({
				promise: new Promise<void>((resolve) => (h.resolveRender = resolve)),
				cancel: h.renderCancel
			}),
			getTextContent: async () => ({ items: [] })
		}),
		getOutline: async () => null,
		getPageIndex: async () => 0,
		getDestination: async () => null,
		cleanup: vi.fn(async () => {})
	};
}

beforeEach(() => {
	h.loadingDestroy.mockClear();
	h.renderCancel.mockClear();
	h.resolveRender = null;
	h.resolveDoc = null;
	h.getDocument.mockReset();
	h.getDocument.mockImplementation(() => ({
		promise: new Promise((resolve) => (h.resolveDoc = resolve)),
		destroy: h.loadingDestroy
	}));
	vi.stubGlobal('fetch', vi.fn(async () => new Response(new Uint8Array([37, 80, 68, 70]), { status: 200 })));
	vi.stubGlobal('IntersectionObserver', class { observe() {} disconnect() {} });
	HTMLCanvasElement.prototype.getContext = vi.fn(() => ({}) as CanvasRenderingContext2D) as never;
});

function props() {
	return { url: '/api/ebooks/files/f/content', token: 't', settings: { ...DEFAULT_SETTINGS }, start: null, onlocation: vi.fn(), ontoc: vi.fn(), onerror: vi.fn() };
}

describe('leaving the PDF reader', () => {
	it('before the document has loaded: no throw, the loading is stopped, a late document is dropped', async () => {
		const view = render(PdfReader, props());
		await waitFor(() => expect(h.getDocument).toHaveBeenCalled());
		expect(() => view.unmount()).not.toThrow();
		expect(h.loadingDestroy).toHaveBeenCalled();
		h.resolveDoc?.(documentProxy());
		await tick();
	});

	it('while a page is rendering: no throw, the render is cancelled', async () => {
		const p = props();
		const view = render(PdfReader, p);
		await waitFor(() => expect(h.getDocument).toHaveBeenCalled());
		h.resolveDoc?.(documentProxy());
		await waitFor(() => expect(h.resolveRender).not.toBeNull());
		expect(() => view.unmount()).not.toThrow();
		expect(h.renderCancel).toHaveBeenCalled();
		expect(h.loadingDestroy).toHaveBeenCalled();
	});

	it('after everything has loaded: no throw (the HAR case)', async () => {
		const p = props();
		const view = render(PdfReader, p);
		await waitFor(() => expect(h.getDocument).toHaveBeenCalled());
		h.resolveDoc?.(documentProxy());
		await waitFor(() => expect(h.resolveRender).not.toBeNull());
		h.resolveRender?.();
		await waitFor(() => expect(p.ontoc).toHaveBeenCalled());
		expect(() => view.unmount()).not.toThrow();
		expect(h.loadingDestroy).toHaveBeenCalledTimes(1);
	});

	it('leaving while the file is still downloading never starts pdf.js', async () => {
		let finish: (r: Response) => void = () => {};
		vi.stubGlobal('fetch', vi.fn(() => new Promise<Response>((resolve) => (finish = resolve))));
		const view = render(PdfReader, props());
		await tick();
		view.unmount();
		finish(new Response(new Uint8Array([1]), { status: 200 }));
		await new Promise((r) => setTimeout(r, 20));
		expect(h.getDocument).not.toHaveBeenCalled();
	});
});
