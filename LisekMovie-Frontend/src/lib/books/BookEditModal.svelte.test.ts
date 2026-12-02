// Faza 33 — the administrator's book editor: locked fields are marked,
// "Przywróć z pliku" is sent with the save, the server's lock list comes
// back, a wrong cover file and bad chapters are refused before sending.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/svelte';
import BookEditModal from './BookEditModal.svelte';

const calls: { url: string; init: RequestInit }[] = [];

beforeEach(() => {
	calls.length = 0;
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string, init: RequestInit = {}) => {
			calls.push({ url, init });
			if (url.endsWith('/cover/candidates')) return new Response('[]', { status: 200 });
			if (init.method === 'PUT' && url.endsWith('/books/b1')) {
				const body = JSON.parse(String(init.body));
				return new Response(JSON.stringify({ ...body, title: body.restore?.includes('title') ? 'Lalka' : body.title, locked_fields: body.restore?.includes('title') ? [] : ['title'] }), { status: 200 });
			}
			return new Response(null, { status: 204 });
		})
	);
});

const book = { id: 'b1', title: 'Moja Lalka', author: 'Prus', narrator: null, series: null, series_index: null, year: 1890, description: null, genre: null, language: null, publisher: null, isbn: null, locked_fields: ['title'], custom_cover: false, chapters_locked: false };

function open(extra: Record<string, unknown> = {}) {
	const onsaved = vi.fn();
	render(BookEditModal, { kind: 'audiobooks', book, token: 't', coverUrl: null, chapters: [{ title: 'Wstęp', start_seconds: 0 }], duration: 600, onclose: vi.fn(), onsaved, ...extra });
	return { onsaved };
}

describe('book editor', () => {
	it('marks a locked field and sends "restore from file" with the save', async () => {
		open();
		expect(screen.getByTestId('locked-title')).toBeTruthy();
		await fireEvent.click(screen.getByRole('button', { name: 'Restore from file' }));
		await fireEvent.click(screen.getByRole('button', { name: 'Save' }));
		await waitFor(() => expect(calls.some((c) => c.init.method === 'PUT')).toBe(true));
		const sent = JSON.parse(String(calls.find((c) => c.init.method === 'PUT')!.init.body));
		expect(sent.restore).toEqual(['title']);
		expect(sent.year).toBe(1890);
		await waitFor(() => expect(screen.queryByTestId('locked-title')).toBeNull());
		await waitFor(() => expect((document.getElementById('book-title') as HTMLInputElement).value).toBe('Lalka'));
	});

	it('refuses a form the server would refuse, without sending it', async () => {
		open();
		const year = screen.getByRole('spinbutton', { name: /Year/ });
		await fireEvent.input(year, { target: { value: '99' } });
		await fireEvent.click(screen.getByRole('button', { name: 'Save' }));
		expect(screen.getByTestId('book-edit-error').textContent).toContain('1000');
		expect(calls.some((c) => c.init.method === 'PUT')).toBe(false);
	});

	it('refuses a cover that is not PNG, JPG or WebP', async () => {
		open();
		await fireEvent.click(screen.getByRole('button', { name: 'Cover' }));
		const input = document.querySelector('input[type=file]') as HTMLInputElement;
		const gif = new File(['GIF89a'], 'a.gif', { type: 'image/gif' });
		Object.defineProperty(input, 'files', { value: [gif], configurable: true });
		await fireEvent.change(input);
		expect(screen.getByTestId('book-edit-error').textContent).toContain('PNG');
		expect(calls.some((c) => c.url.endsWith('/cover') && c.init.method === 'PUT')).toBe(false);
	});

	it('saves chapters checked and sorted', async () => {
		open();
		await fireEvent.click(screen.getByRole('button', { name: 'Chapters' }));
		await fireEvent.click(screen.getByRole('button', { name: 'Add chapter' }));
		const starts = screen.getAllByRole('textbox', { name: 'Start' });
		await fireEvent.input(starts[1], { target: { value: '5:00' } });
		await fireEvent.click(screen.getByRole('button', { name: 'Save chapters' }));
		await waitFor(() => expect(calls.some((c) => c.url.endsWith('/chapters'))).toBe(true));
		const sent = JSON.parse(String(calls.find((c) => c.url.endsWith('/chapters'))!.init.body));
		expect(sent).toEqual([
			{ title: 'Wstęp', start_seconds: 0 },
			{ title: 'Chapter 2', start_seconds: 300 }
		]);
	});
});
