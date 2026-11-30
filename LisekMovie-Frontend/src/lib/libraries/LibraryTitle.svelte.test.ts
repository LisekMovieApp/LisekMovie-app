import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/svelte';
import LibraryTitle from './LibraryTitle.svelte';
import { cleanSubtitle, subtitleProblem } from './types';

describe('LibraryTitle (Faza 28)', () => {
	it('shows the subtitle under the name', () => {
		render(LibraryTitle, { name: 'Filmy', subtitle: '  Anime ' });
		expect(screen.getByRole('heading', { name: 'Filmy' })).toBeTruthy();
		expect(screen.getByTestId('library-subtitle').textContent).toContain('Anime');
	});

	it('renders nothing extra without a subtitle', () => {
		const { container } = render(LibraryTitle, { name: 'Seriale', subtitle: '   ' });
		expect(screen.getByRole('heading', { name: 'Seriale' })).toBeTruthy();
		expect(container.querySelector('[data-testid="library-subtitle"]')).toBeNull();
	});

	it('fits a navigation item', () => {
		const { container } = render(LibraryTitle, { name: 'Muzyka', subtitle: 'Winyle', size: 'nav' });
		expect(container.querySelector('h1')).toBeNull();
		expect(screen.getByTestId('library-subtitle').textContent).toBe('Winyle');
	});

	it('cleans and checks subtitles like the server', () => {
		expect(cleanSubtitle('  Anime   i   manga ')).toBe('Anime i manga');
		expect(cleanSubtitle('   ')).toBeNull();
		expect(subtitleProblem('x'.repeat(80))).toBeNull();
		expect(subtitleProblem('x'.repeat(81))).toBe('admin.subtitle_too_long');
	});
});
