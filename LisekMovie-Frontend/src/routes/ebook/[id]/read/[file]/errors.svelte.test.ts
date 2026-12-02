// Faza 33 — a reader's error reaches the page. In Faza 32 the error
// boundary's `{#snippet failed}` shadowed the page's `failed` state inside
// the boundary, so `onerror={(c) => (failed = c)}` wrote to the snippet and
// the page stayed on an empty reader without any message.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen } from '@testing-library/svelte';
import ReaderPage from './+page.svelte';

vi.mock('$app/state', async () => {
	const { createMockPageState } = await import('$lib/testing/mockPageState.svelte');
	const { page } = createMockPageState({ id: 'book-1', file: 'file-1' });
	return { page };
});
vi.mock('$app/paths', () => ({ resolve: (route: string) => route, base: '', assets: '' }));
vi.mock('$lib/auth', () => ({ getSessionCookieClientSide: () => 'tok', buildAuthHeader: () => ({}) }));
const { fetchEbook } = vi.hoisted(() => ({ fetchEbook: vi.fn() }));
vi.mock('$lib/ebooks/api', async (importOriginal) => ({ ...(await importOriginal<typeof import('$lib/ebooks/api')>()), fetchEbook, saveReading: vi.fn(async () => undefined) }));
vi.mock('$lib/ebooks/readers/EpubReader.svelte', async () => ({ default: (await import('$lib/testing/FailingReader.svelte')).default }));

beforeEach(() => {
	vi.stubGlobal('fetch', vi.fn(async () => new Response(null, { status: 204 })));
	fetchEbook.mockResolvedValue({
		book: { id: 'book-1', title: 'Lalka' },
		files: [{ id: 'file-1', reader: 'epub', format: 'epub', name: 'lalka.epub', convertible: false }],
		progress: null,
		annotations: []
	});
});

describe('reader errors', () => {
	it('an error from the reader is shown with a retry and the original to download', async () => {
		render(ReaderPage);
		const alert = await screen.findByTestId('reader-error');
		expect(alert.textContent).toContain('damaged');
		expect(screen.getByRole('button', { name: 'Try again' })).toBeTruthy();
		expect(screen.getByRole('link', { name: /Download the original/ }).getAttribute('href')).toContain('/api/ebooks/files/file-1/download');
	});
});
