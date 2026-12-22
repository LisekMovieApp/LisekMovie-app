// Faza 19 / 36 — the account menu: the avatar opens one card with who is
// signed in and the role (left of the avatar, no second avatar), then the
// profile link, About, the notification switch for this device, the admin
// panel only for administrators, and Log out at the very bottom. A proper
// ARIA menu: arrow keys, Home/End, Esc back to the avatar, click outside.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import UserMenu from './UserMenu.svelte';

vi.mock('$app/state', async () => {
	const { createMockPageState } = await import('$lib/testing/mockPageState.svelte');
	const { page } = createMockPageState({});
	return { page };
});
vi.mock('$app/paths', () => ({ resolve: (route: string) => route, base: '', assets: '' }));
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$lib/auth', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/auth')>();
	return { ...actual, getSessionCookieClientSide: () => 'tok' };
});

beforeEach(() => {
	localStorage.clear();
});

function avatar() {
	return screen.getByRole('button', { name: 'Account menu' });
}
function card() {
	return screen.getByTestId('account-card');
}
function entriesOf(menu: HTMLElement) {
	return [...menu.querySelectorAll<HTMLElement>('[role^="menuitem"]')];
}
async function openByClick() {
	await fireEvent.click(avatar());
	await tick();
}

describe('UserMenu', () => {
	it('is a closed menu button that controls the menu', () => {
		render(UserMenu, { username: 'lemon', isAdmin: false });
		expect(avatar().getAttribute('aria-haspopup')).toBe('menu');
		expect(avatar().getAttribute('aria-expanded')).toBe('false');
		const id = avatar().getAttribute('aria-controls');
		expect(id).toBeTruthy();
		expect(document.getElementById(id!)?.getAttribute('role')).toBe('menu');
		// Closed: still in the page (the notification socket lives there) but hidden and inert.
		expect(card().getAttribute('data-state')).toBe('closed');
		expect(card().getAttribute('aria-hidden')).toBe('true');
		expect(card().inert || card().hasAttribute('inert')).toBe(true);
		expect(screen.queryByRole('menu')).toBeNull();
	});

	it('shows the user, the role and the entries in order', async () => {
		render(UserMenu, { username: 'lemon', isAdmin: false });
		await openByClick();
		expect(avatar().getAttribute('aria-expanded')).toBe('true');
		expect(card().getAttribute('data-state')).toBe('open');
		expect(card().inert || card().hasAttribute('inert')).toBe(false);
		expect(within(card()).getByText('lemon').tagName).toBe('STRONG');
		expect(within(card()).getByText(/Signed in as:/)).toBeTruthy();
		expect(within(card()).getByText('Role: User')).toBeTruthy();

		const menu = screen.getByRole('menu');
		const entries = entriesOf(menu);
		expect(entries[0].textContent).toMatch(/Playlists/);
		expect(entries[0].getAttribute('href')).toBe('/playlists');
		expect(entries[1].textContent).toMatch(/Profile settings/);
		expect(entries[1].getAttribute('href')).toBe('/settings/profile');
		expect(entries[2].textContent).toMatch(/About/);
		expect(
			within(menu).getByRole('menuitemcheckbox', { name: /Notifications: Turn on/ })
		).toBeTruthy();
		expect(within(menu).queryByRole('menuitem', { name: /Admin Panel/ })).toBeNull();
		expect(entries.at(-1)?.textContent).toMatch(/Log out/);
	});

	it('has no second avatar inside the card', async () => {
		render(UserMenu, { username: 'lemon', isAdmin: false, avatarUrl: '/api/users/1/avatar?v=2' });
		await openByClick();
		expect(card().querySelector('img')).toBeNull();
		expect(within(card()).queryByText('L')).toBeNull();
		expect(document.querySelectorAll('img')).toHaveLength(1);
	});

	it('offers the admin panel to administrators', async () => {
		render(UserMenu, { username: 'admin', isAdmin: true });
		await openByClick();
		expect(screen.getByText('Role: Administrator')).toBeTruthy();
		// Faza 43: the main panel is the admin's first page.
		expect(screen.getByRole('menuitem', { name: /Admin Panel/ }).getAttribute('href')).toBe(
			'/admin/dashboard'
		);
	});

	it('shows the avatar picture, or the initial without one', async () => {
		const { unmount } = render(UserMenu, {
			username: 'lemon',
			isAdmin: false,
			avatarUrl: '/api/users/1/avatar?v=2'
		});
		const img = avatar().querySelector('img');
		expect(img?.getAttribute('src')).toBe('/api/users/1/avatar?v=2');
		unmount();
		render(UserMenu, { username: 'lemon', isAdmin: false });
		expect(avatar().querySelector('img')).toBeNull();
		expect(avatar().textContent?.trim()).toBe('L');
	});

	it('toggles with a second click on the avatar', async () => {
		render(UserMenu, { username: 'lemon', isAdmin: false });
		await openByClick();
		await openByClick();
		expect(avatar().getAttribute('aria-expanded')).toBe('false');
		expect(card().getAttribute('data-state')).toBe('closed');
	});

	it('closes on Escape and gives the focus back to the avatar', async () => {
		render(UserMenu, { username: 'lemon', isAdmin: false });
		await openByClick();
		screen.getByRole('menuitem', { name: /About/ }).focus();
		await fireEvent.keyDown(window, { key: 'Escape' });
		expect(avatar().getAttribute('aria-expanded')).toBe('false');
		expect(card().getAttribute('data-state')).toBe('closed');
		expect(document.activeElement).toBe(avatar());
	});

	it('closes on a click outside, not on a click inside', async () => {
		render(UserMenu, { username: 'lemon', isAdmin: false });
		await openByClick();
		await fireEvent.click(within(card()).getByText(/Signed in as:/));
		expect(avatar().getAttribute('aria-expanded')).toBe('true');
		await fireEvent.click(document.body);
		expect(avatar().getAttribute('aria-expanded')).toBe('false');
	});

	it('closes when an entry is chosen', async () => {
		render(UserMenu, { username: 'lemon', isAdmin: false });
		await openByClick();
		await fireEvent.click(screen.getByRole('menuitem', { name: /Profile settings/ }));
		expect(avatar().getAttribute('aria-expanded')).toBe('false');
	});

	it('moves through the entries with the arrow keys, Home and End', async () => {
		render(UserMenu, { username: 'admin', isAdmin: true });
		avatar().focus();
		await fireEvent.keyDown(avatar(), { key: 'ArrowDown' });
		await tick();
		const menu = screen.getByRole('menu');
		const entries = entriesOf(menu);
		expect(document.activeElement).toBe(entries[0]);
		await fireEvent.keyDown(menu, { key: 'ArrowDown' });
		expect(document.activeElement).toBe(entries[1]);
		await fireEvent.keyDown(menu, { key: 'ArrowUp' });
		await fireEvent.keyDown(menu, { key: 'ArrowUp' });
		expect(document.activeElement).toBe(entries.at(-1));
		await fireEvent.keyDown(menu, { key: 'Home' });
		expect(document.activeElement).toBe(entries[0]);
		await fireEvent.keyDown(menu, { key: 'End' });
		expect(document.activeElement?.textContent).toMatch(/Log out/);
	});

	it('opens on ArrowUp with the last entry focused', async () => {
		render(UserMenu, { username: 'lemon', isAdmin: false });
		await fireEvent.keyDown(avatar(), { key: 'ArrowUp' });
		await tick();
		expect(document.activeElement?.textContent).toMatch(/Log out/);
	});
});
