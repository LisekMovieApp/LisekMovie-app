// Faza 29 — the shared dialog shell: the body scrolls on its own inside a
// viewport-high panel while the footer stays outside it (always visible),
// the page behind is locked, and unsaved changes are not lost by Esc or a
// click on the backdrop.
import { describe, expect, it, vi } from 'vitest';
import { createRawSnippet } from 'svelte';
import { fireEvent, render, screen } from '@testing-library/svelte';
import Modal from './Modal.svelte';

const long = createRawSnippet(() => ({ render: () => `<div>${'<p>wiersz</p>'.repeat(200)}<input aria-label="pole" /></div>` }));
const footer = createRawSnippet(() => ({ render: () => '<div><button type="submit">Zapisz</button></div>' }));

describe('Modal', () => {
	it('keeps the footer outside the scrolling body and fits the viewport', () => {
		const { container } = render(Modal, { props: { title: 'Dodaj bibliotekę', onclose: vi.fn(), children: long, footer } });
		const dialog = screen.getByRole('dialog');
		const body = screen.getByTestId('modal-body');
		const foot = screen.getByTestId('modal-footer');
		expect(dialog.className).toContain('max-h-[calc(100dvh-1.5rem)]');
		expect(dialog.className).toContain('flex-col');
		expect(body.className).toContain('overflow-y-auto');
		expect(body.className).toContain('min-h-0');
		expect(body.className).toContain('overscroll-contain');
		expect(body.contains(foot)).toBe(false);
		expect(foot.className).toContain('shrink-0');
		expect(foot.querySelector('button')?.textContent).toBe('Zapisz');
		expect(document.body.style.overflow).toBe('hidden');
		expect(container.ownerDocument.activeElement?.getAttribute('aria-label')).toBe('pole');
	});

	it('closes on Esc and the backdrop when nothing changed', async () => {
		const onclose = vi.fn();
		render(Modal, { props: { title: 'X', onclose, children: long, footer } });
		await fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
		expect(onclose).toHaveBeenCalledTimes(1);
		await fireEvent.click(screen.getByRole('presentation'));
		expect(onclose).toHaveBeenCalledTimes(2);
	});

	it('asks before throwing away unsaved changes', async () => {
		const onclose = vi.fn();
		render(Modal, { props: { title: 'X', onclose, dirty: true, children: long, footer } });
		await fireEvent.click(screen.getByRole('presentation'));
		expect(onclose).not.toHaveBeenCalled();
		const alert = screen.getByRole('alert');
		expect(screen.queryByText('Zapisz')).toBeNull();
		await fireEvent.click(alert.querySelectorAll('button')[0] as HTMLElement);
		expect(screen.getByText('Zapisz')).toBeTruthy();
		await fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
		await fireEvent.click(screen.getByRole('alert').querySelectorAll('button')[1] as HTMLElement);
		expect(onclose).toHaveBeenCalledTimes(1);
	});
});
