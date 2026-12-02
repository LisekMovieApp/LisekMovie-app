// Faza 32 — the reader page: one request for the book (the HAR showed two
// identical GET /api/ebooks/books/{id}), and a reader that fails shows
// "Coś poszło nie tak" with a retry instead of taking the page down.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/svelte';
import ReaderPage from './+page.svelte';

vi.mock('$app/state', async () => {
	const { createMockPageState } = await import('$lib/testing/mockPageState.svelte');
	const { page } = createMockPageState({ id: 'book-1', file: 'file-1' });
	return { page };
});
vi.mock('$app/paths', () => ({ resolve: (route: string) => route, base: '', assets: '' }));
vi.mock('$lib/auth', () => ({ getSessionCookieClientSide: () => 'tok', buildAuthHeader: () => ({}) }));

const { fetchEbook } = vi.hoisted(() => ({ fetchEbook: vi.fn() }));
vi.mock('$lib/ebooks/api', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/ebooks/api')>();
	return { ...actual, fetchEbook, saveReading: vi.fn(async () => undefined) };
});
vi.mock('$lib/ebooks/readers/PdfReader.svelte', async () => ({ default: (await import('$lib/testing/Thrower.svelte')).default }));

beforeEach(() => {
	vi.spyOn(console, 'error').mockImplementation(() => {});
	vi.stubGlobal('fetch', vi.fn(async () => new Response(null, { status: 204 })));
	fetchEbook.mockReset();
	fetchEbook.mockResolvedValue({
		book: { id: 'book-1', title: 'Harry Potter i Kamień Filozoficzny' },
		files: [{ id: 'file-1', reader: 'pdf', format: 'pdf', name: 'hp.pdf', convertible: false }],
		progress: null,
		annotations: []
	});
});

describe('/ebook/[id]/read/[file]', () => {
	it('asks for the book once', async () => {
		render(ReaderPage);
		await waitFor(() => expect(fetchEbook).toHaveBeenCalled());
		await new Promise((r) => setTimeout(r, 30));
		expect(fetchEbook).toHaveBeenCalledTimes(1);
	});

	it('a reader that fails shows the fallback with a retry', async () => {
		render(ReaderPage);
		expect(await screen.findByTestId('error-fallback')).toBeTruthy();
		expect(screen.getByRole('button', { name: 'Try again' })).toBeTruthy();
	});
});
