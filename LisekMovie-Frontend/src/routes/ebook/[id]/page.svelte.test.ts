// Faza 32 — opening a book asks for it once (the HAR showed two identical
// GET /api/ebooks/books/{id}: the effect read `token` after writing it).
import { describe, it, expect, vi } from 'vitest';
import { render, waitFor } from '@testing-library/svelte';
import BookPage from './+page.svelte';

vi.mock('$app/state', async () => {
	const { createMockPageState } = await import('$lib/testing/mockPageState.svelte');
	const { page } = createMockPageState({ id: 'book-1' });
	return { page };
});
vi.mock('$app/paths', () => ({ resolve: (route: string) => route, base: '', assets: '' }));
vi.mock('$lib/auth', () => ({ getSessionCookieClientSide: () => 'tok', buildAuthHeader: () => ({}) }));
const { fetchEbook } = vi.hoisted(() => ({ fetchEbook: vi.fn() }));
vi.mock('$lib/ebooks/api', async (importOriginal) => ({ ...(await importOriginal<typeof import('$lib/ebooks/api')>()), fetchEbook }));

describe('/ebook/[id]', () => {
	it('asks for the book once', async () => {
		fetchEbook.mockResolvedValue({ book: { id: 'book-1', title: 'Lalka', has_cover: false }, files: [], progress: null, annotations: [] });
		render(BookPage);
		await waitFor(() => expect(fetchEbook).toHaveBeenCalled());
		await new Promise((r) => setTimeout(r, 30));
		expect(fetchEbook).toHaveBeenCalledTimes(1);
	});
});
