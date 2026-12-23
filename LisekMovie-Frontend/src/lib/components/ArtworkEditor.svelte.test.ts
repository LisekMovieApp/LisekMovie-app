// Faza 50 — a season's poster can be picked from what the plugins have.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/svelte';
import ArtworkEditor from './ArtworkEditor.svelte';

const { fetchSeasonPosters, setSeasonPoster } = vi.hoisted(() => ({
	fetchSeasonPosters: vi.fn(),
	setSeasonPoster: vi.fn()
}));

vi.mock('$lib/auth', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/auth')>();
	return { ...actual, getSessionCookieClientSide: () => 'tok' };
});
vi.mock('$lib/admin/mediaItems', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/admin/mediaItems')>();
	return { ...actual, fetchSeasonPosters, setSeasonPoster };
});

const wait = () => new Promise((resolve) => setTimeout(resolve, 0));
const choice = {
	provider: 'tmdb',
	url: 'https://img.example/original/a.jpg',
	preview_url: 'https://img.example/w342/a.jpg',
	language: 'pl',
	score: 5.4,
	width: 1000,
	height: 1500
};

beforeEach(() => {
	fetchSeasonPosters.mockReset().mockResolvedValue({ posters: [choice], failures: [] });
	setSeasonPoster.mockReset().mockResolvedValue('/api/media/ep1/seasons/2/poster?v=9');
});

describe('ArtworkEditor', () => {
	it('asks the plugins only on demand and saves the chosen poster', async () => {
		render(ArtworkEditor, { itemId: 'ep1', kind: 'poster', version: 1, season: 2 });
		await wait();
		expect(fetchSeasonPosters).not.toHaveBeenCalled();
		await fireEvent.click(screen.getByRole('button', { name: 'Choose from plugins' }));
		await wait();
		expect(fetchSeasonPosters).toHaveBeenCalledWith('tok', 'ep1', 2);
		await fireEvent.click(screen.getByRole('button', { name: 'pl · 1000×1500 · TMDB' }));
		await wait();
		expect(setSeasonPoster).toHaveBeenCalledWith('tok', 'ep1', 2, choice.url);
		expect(screen.getByRole('status')).toBeTruthy();
	});

	it('says so when the plugins have nothing or do not answer', async () => {
		fetchSeasonPosters.mockRejectedValueOnce(new Error('down'));
		render(ArtworkEditor, { itemId: 'ep1', kind: 'poster', version: 1, season: 2 });
		await wait();
		const button = screen.getByRole('button', { name: 'Choose from plugins' });
		await fireEvent.click(button);
		await wait();
		expect(screen.getByRole('alert')).toBeTruthy();
		fetchSeasonPosters.mockResolvedValueOnce({ posters: [], failures: [] });
		await fireEvent.click(button);
		await wait();
		expect(screen.queryByRole('button', { name: 'Choose from plugins' })).toBeNull();
	});

	it('offers nothing of the kind for a film', async () => {
		render(ArtworkEditor, { itemId: 'm1', kind: 'poster', version: 1 });
		await wait();
		expect(screen.queryByRole('button', { name: 'Choose from plugins' })).toBeNull();
	});
});
