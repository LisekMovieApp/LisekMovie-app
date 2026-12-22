// Faza 46 — the "⋮" menu (registry, keys, no empty button), the removal
// window (modes, typed confirmation, a read-only disk) and the card chips.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import MoreMenu from '$lib/components/MoreMenu.svelte';
import DeleteItemModal from './DeleteItemModal.svelte';
import { REGISTRY, entriesFor, type ItemKind } from './menu';
import { episodeCode, formatBytes, timeLeft } from './api';
import { fileFlags, flagOf } from './flags.svelte';
import type { Plan } from './api';

afterEach(() => vi.unstubAllGlobals());

const ctx = (isAdmin: boolean, kind: ItemKind, features: string[] = []) => ({
	isAdmin,
	kind,
	features: new Set(features)
});

describe('menu registry', () => {
	it('gives admins Re-upload and Usuń, Usuń last and marked as danger', () => {
		const ids = entriesFor(ctx(true, 'movie')).map((e) => e.id);
		expect(ids).toEqual(['reupload', 'remove']);
		expect(REGISTRY.find((e) => e.id === 'remove')?.danger).toBe(true);
	});

	it('gives an ordinary account nothing (no dead entries)', () => {
		for (const kind of ['movie', 'concert', 'series', 'season', 'episode'] as ItemKind[]) {
			expect(entriesFor(ctx(false, kind))).toEqual([]);
		}
	});

	it('shows "Dodaj do playlisty" only behind the playlists flag', () => {
		expect(entriesFor(ctx(false, 'movie')).some((e) => e.id === 'add_to_playlist')).toBe(false);
		expect(entriesFor(ctx(false, 'movie', ['playlists'])).map((e) => e.id)).toEqual([
			'add_to_playlist'
		]);
		// Faza 49: a season adds all its episodes.
		expect(
			entriesFor(ctx(true, 'season', ['playlists'])).some((e) => e.id === 'add_to_playlist')
		).toBe(true);
	});
});

describe('MoreMenu', () => {
	it('renders no button without entries', () => {
		render(MoreMenu, { props: { entries: [] } });
		expect(screen.queryByTestId('more-menu')).toBeNull();
	});

	it('opens with the arrow key, moves focus, closes on Escape back to the button', async () => {
		const first = vi.fn();
		const second = vi.fn();
		render(MoreMenu, {
			props: {
				entries: [
					{ labelKey: 'files.menu.reupload', onselect: first, id: 'reupload' },
					{ labelKey: 'files.menu.remove', onselect: second, id: 'remove', danger: true }
				]
			}
		});
		const button = screen.getByRole('button', { name: /więcej|more/i });
		expect(button.getAttribute('aria-expanded')).toBe('false');
		await fireEvent.keyDown(button, { key: 'ArrowDown' });
		await waitFor(() => expect(button.getAttribute('aria-expanded')).toBe('true'));
		const items = screen.getAllByRole('menuitem');
		expect(items).toHaveLength(2);
		await waitFor(() => expect(document.activeElement).toBe(items[0]));
		await fireEvent.keyDown(items[0], { key: 'End' });
		expect(document.activeElement).toBe(items[1]);
		await fireEvent.keyDown(items[1], { key: 'ArrowDown' });
		expect(document.activeElement).toBe(items[0]);
		await fireEvent.keyDown(items[0], { key: 'Escape' });
		await waitFor(() => expect(screen.queryAllByRole('menuitem')).toHaveLength(0));
		expect(document.activeElement).toBe(button);
		expect(first).not.toHaveBeenCalled();
	});

	it('runs the chosen entry and closes', async () => {
		const remove = vi.fn();
		render(MoreMenu, {
			props: { entries: [{ labelKey: 'files.menu.remove', onselect: remove, id: 'remove' }] }
		});
		await fireEvent.click(screen.getByRole('button', { name: /więcej|more/i }));
		await fireEvent.click(await screen.findByRole('menuitem'));
		expect(remove).toHaveBeenCalledOnce();
		await waitFor(() => expect(screen.queryAllByRole('menuitem')).toHaveLength(0));
	});
});

function plan(over: Partial<Plan> = {}): Plan {
	return {
		plan_id: 'p1',
		scope: 'item',
		mode: 'library',
		title: 'Film',
		library_id: '11111111-1111-4111-8111-111111111111',
		items: [
			{
				id: '22222222-2222-4222-8222-222222222222',
				title: 'Film',
				year: 2020,
				item_type: 'movie',
				season: null,
				episode: null,
				file_path: '/media/filmy/Film (2020)/Film.mkv',
				size: 1_500_000_000,
				missing: false
			}
		],
		seasons: 0,
		files: [],
		companions: [],
		folders: [],
		delete_count: 0,
		delete_bytes: 0,
		impact: {
			watching_now: 0,
			tv_channels: 0,
			tv_entries: 0,
			collections: 0,
			my_list: 0,
			user_data: 2,
			game_daily: 0
		},
		problems: [],
		disk_writable: true,
		typed_confirmation: false,
		waiting_group: null,
		reupload_days: 7,
		exclude_from_scan: false,
		...over
	} as Plan;
}

function stubPlans(make: (body: { mode: string }) => Plan) {
	const calls: { url: string; body: Record<string, unknown> | null }[] = [];
	const fetchMock = vi.fn(async (url: string, init?: RequestInit) => {
		const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : null;
		calls.push({ url, body });
		if (url.endsWith('/plan')) {
			return new Response(JSON.stringify(make(body as { mode: string })), { status: 200 });
		}
		return new Response(
			JSON.stringify({
				removed_items: 1,
				kept_items: [],
				files: [],
				files_removed: 0,
				bytes_removed: 0,
				folders_removed: [],
				redirect_kind: 'library',
				redirect_id: null,
				reupload_group: null,
				sessions_ended: 0
			}),
			{ status: 200 }
		);
	});
	vi.stubGlobal('fetch', fetchMock);
	return calls;
}

describe('DeleteItemModal', () => {
	it('removes from Lisek only, by the plan id, after one click', async () => {
		const calls = stubPlans(() => plan());
		const ondone = vi.fn();
		render(DeleteItemModal, {
			props: { token: 't', itemId: 'x', scope: 'item', onclose: () => {}, ondone }
		});
		const confirm = await screen.findByTestId('remove-confirm');
		await waitFor(() => expect((confirm as HTMLButtonElement).disabled).toBe(false));
		await fireEvent.click(confirm);
		await waitFor(() => expect(ondone).toHaveBeenCalledOnce());
		const execute = calls.find((c) => c.url.endsWith('/remove'));
		expect(execute?.body?.plan_id).toBe('p1');
		expect((execute?.body?.plan as { mode: string }).mode).toBe('library');
	});

	it('asks for the typed confirmation before deleting from disk', async () => {
		stubPlans((b) =>
			b.mode === 'disk'
				? plan({
						mode: 'disk',
						typed_confirmation: true,
						delete_count: 1,
						delete_bytes: 1_500_000_000
					})
				: plan()
		);
		render(DeleteItemModal, {
			props: { token: 't', itemId: 'x', scope: 'item', onclose: () => {}, ondone: () => {} }
		});
		await fireEvent.click(await screen.findByTestId('mode-disk'));
		const input = (await screen.findByTestId('typed-confirm')) as HTMLInputElement;
		const confirm = screen.getByTestId('remove-confirm') as HTMLButtonElement;
		expect(confirm.disabled).toBe(true);
		await fireEvent.input(input, { target: { value: 'nie' } });
		expect(confirm.disabled).toBe(true);
		await fireEvent.input(input, { target: { value: 'usuń' } });
		await waitFor(() => expect(confirm.disabled).toBe(false));
	});

	it('greys out the disk mode when the folder is read-only', async () => {
		stubPlans((b) => (b.mode === 'disk' ? plan({ mode: 'disk', disk_writable: false }) : plan()));
		render(DeleteItemModal, {
			props: { token: 't', itemId: 'x', scope: 'item', onclose: () => {}, ondone: () => {} }
		});
		await waitFor(() =>
			expect((screen.getByTestId('mode-disk') as HTMLInputElement).disabled).toBe(true)
		);
		expect((screen.getByTestId('mode-library') as HTMLInputElement).disabled).toBe(false);
	});

	it('opens in re-upload mode from "Re-upload…" and keeps the file by default', async () => {
		const calls = stubPlans((b) => plan({ mode: b.mode as Plan['mode'] }));
		render(DeleteItemModal, {
			props: {
				token: 't',
				itemId: 'x',
				scope: 'item',
				reupload: true,
				onclose: () => {},
				ondone: () => {}
			}
		});
		expect((await screen.findByTestId('reupload-keep')) as HTMLInputElement).toHaveProperty(
			'checked',
			true
		);
		await waitFor(() => expect(calls.some((c) => c.body?.mode === 'reupload_keep')).toBe(true));
	});
});

describe('chips and helpers', () => {
	it('prefers "missing" over "re-uploaded"', () => {
		fileFlags.missing = { a: true };
		fileFlags.reuploaded = { a: '2026-12-01T00:00:00Z', b: '2026-12-01T00:00:00Z' };
		expect(flagOf('a')).toBe('missing');
		expect(flagOf('b')).toBe('reuploaded');
		expect(flagOf('c')).toBeNull();
	});

	it('formats sizes, time left and episode codes', () => {
		expect(formatBytes(1_500_000_000, 'en-US')).toBe('1.5 GB');
		expect(formatBytes(512)).toBe('512 B');
		const now = Date.parse('2026-12-21T00:00:00Z');
		expect(timeLeft('2026-12-24T05:00:00Z', now)).toEqual({ days: 3, hours: 5 });
		expect(timeLeft('2026-12-20T00:00:00Z', now)).toEqual({ days: 0, hours: 0 });
		expect(episodeCode(1, 2)).toBe('S01E02');
		expect(episodeCode(null, 2)).toBe('');
	});
});
