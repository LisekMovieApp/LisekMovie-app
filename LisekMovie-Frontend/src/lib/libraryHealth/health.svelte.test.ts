// Faza 51 — the panel of library problems: counters and lists, hiding for
// good and showing again, a merge that is sent exactly as previewed, the
// word about a missing backup, the choice between two files of a film.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import pl from '$lib/i18n/pl.json';
import en from '$lib/i18n/en.json';
import LibraryHealthSection from './LibraryHealthSection.svelte';
import VersionPicker from './VersionPicker.svelte';
import {
	HEALTH_GROUPS,
	healthErrorKey,
	issuesPath,
	mergeKindOf,
	resolutionLabel,
	shortPath
} from './api';
import { AdminApiError } from '$lib/admin/api';

const A = '00000000-0000-0000-0000-00000000000a';
const B = '00000000-0000-0000-0000-00000000000b';

const duplicate = {
	id: 'i1',
	kind: 'duplicate_series',
	library_id: 'l1',
	library_name: 'Seriale',
	item_id: A,
	confidence: 'high',
	title: 'Na ratunek 112',
	status: 'open',
	first_seen_at: '2026-12-20T10:00:00Z',
	last_seen_at: '2026-12-20T10:00:00Z',
	details: {
		reasons: ['same_title'],
		members: [
			{
				id: A,
				item_id: A,
				title: 'Na ratunek 112',
				files: 10,
				path: '/tv/Na ratunek 112',
				size: null,
				height: null
			},
			{
				id: B,
				item_id: B,
				title: 'Na Ratunek 112',
				files: 3,
				path: '/tv/Na Ratunek 112',
				size: null,
				height: null
			}
		]
	}
};
const preview = {
	kind: 'series',
	library_id: 'l1',
	target: A,
	target_reason: 'episodes',
	plan_id: 'plan-1',
	reversible: false,
	moved_episodes: 3,
	moved_files: 3,
	conflict_count: 1,
	conflicts: [
		{
			season: 1,
			episode: 2,
			keep: 'f1',
			files: [
				{
					item_id: 'f1',
					path: '/tv/a/s01e02.mkv',
					size: 2_000_000_000,
					height: 1080,
					codec: 'h264'
				},
				{ item_id: 'f2', path: '/tv/b/s01e02.mkv', size: 900_000_000, height: 720, codec: 'h264' }
			]
		}
	],
	members: duplicate.details.members.map((m) => ({
		...m,
		episodes: m.files,
		seasons: [1],
		edited: false,
		added_at: '2026-12-01T10:00:00Z',
		ids: {}
	})),
	user_data: {
		users: 2,
		watched: 4,
		in_progress: 0,
		my_list: 1,
		collections: 0,
		playlists: 0,
		tv_slots: 0
	}
};

type Call = { path: string; method: string; body: unknown };
let calls: Call[];
let overview: Record<string, unknown>;
let issues: unknown[];

function answer(
	path: string,
	method: string,
	body: { request?: { target?: string | null } } & Record<string, unknown>
) {
	if (path.endsWith('/library-health/summary')) return overview;
	if (path.includes('/library-health?')) {
		const q = new URL(path, 'http://x').searchParams;
		const wanted = q.get('status') === 'ignored' || q.get('group') === 'duplicates' ? issues : [];
		return { issues: wanted, total: wanted.length };
	}
	if (path.endsWith('/merge-preview'))
		return {
			...preview,
			target: body.target ?? A,
			target_reason: body.target ? 'chosen' : 'episodes',
			plan_id: body.target ? 'plan-2' : 'plan-1'
		};
	if (path.endsWith('/merge'))
		return {
			target: A,
			item_id: A,
			title: 'Na ratunek 112',
			moved_episodes: 3,
			versions: 1,
			excluded_files: 0
		};
	if (path.endsWith('/merge-all'))
		return {
			backup: null,
			merged: 1,
			results: [{ issue_id: 'i1', title: 'x', ok: true, error: null }]
		};
	if (path.endsWith('/ignore') || path.endsWith('/unignore')) return { changed: 1 };
	if (path.endsWith('/recheck')) return { running: false, done: 0, total: 0, finished_at: null };
	if (path.endsWith('/versions'))
		return [
			{
				id: A,
				main: true,
				height: 1080,
				codec: 'h264',
				size: 2_000_000_000,
				file_name: 'film.mkv',
				label: null
			},
			{
				id: B,
				main: false,
				height: 2160,
				codec: 'hevc',
				size: 9_000_000_000,
				file_name: 'film.4k.mkv',
				label: null
			}
		];
	if (method === 'GET') return [];
	return {};
}

beforeEach(() => {
	calls = [];
	issues = [duplicate];
	overview = {
		groups: { duplicates: 1, unmatched: 0, artwork: 0, read_errors: 0, naming: 0 },
		kinds: { duplicate_series: 1 },
		open: 1,
		ignored: 0,
		certain_duplicates: 1,
		can_back_up: false,
		check: { running: false, done: 0, total: 0, finished_at: null }
	};
	vi.stubGlobal(
		'fetch',
		vi.fn(async (input: string, init?: RequestInit) => {
			const body = init?.body ? JSON.parse(String(init.body)) : {};
			calls.push({ path: String(input), method: init?.method ?? 'GET', body });
			return new Response(JSON.stringify(answer(String(input), init?.method ?? 'GET', body)), {
				status: 200,
				headers: { 'Content-Type': 'application/json' }
			});
		})
	);
});
afterEach(() => vi.unstubAllGlobals());

const sent = (end: string) => calls.filter((c) => c.path.endsWith(end));

describe('words and helpers', () => {
	it('has words for every group, kind and reason in both languages', () => {
		for (const words of [pl.library_health, en.library_health]) {
			for (const g of HEALTH_GROUPS) {
				expect(words.group[g.id]).toBeTruthy();
				expect(words.group_hint[g.id]).toBeTruthy();
			}
			// The kinds and codes of `lisek_db::health` and `lisek_db::merge`.
			for (const kind of [
				'unmatched',
				'doubtful_match',
				'wrong_name_id',
				'missing_artwork',
				'unreadable',
				'pictures_failed',
				'decode_warnings',
				'no_episode_number',
				'film_among_series',
				'series_among_films',
				'extra_as_item',
				'empty_folder',
				'numbering_gap',
				'same_file'
			])
				expect(words.kind, kind).toHaveProperty(kind);
			for (const why of ['same_id', 'same_folder', 'same_title', 'similar_title', 'same_episode'])
				expect(words.why, why).toHaveProperty(why);
			for (const reason of [
				'truncated',
				'file_not_found',
				'permission_denied',
				'timeout',
				'no_video',
				'disk_error',
				'unsupported_codec',
				'damaged',
				'unreadable'
			])
				expect(words.reason, reason).toHaveProperty(reason);
			for (const reason of ['edited', 'episodes', 'oldest', 'chosen'])
				expect(words.merge, reason).toHaveProperty(`reason_${reason}`);
		}
	});

	it('names resolutions, paths, addresses and errors', () => {
		expect([2160, 1080, 816, 1036, 720, 480, 4320].map(resolutionLabel)).toEqual([
			'4K',
			'1080p',
			'720p',
			'1080p',
			'720p',
			'480p',
			'8K'
		]);
		expect(resolutionLabel(null)).toBe('');
		expect(shortPath('/mnt/tv/Show/Season 1/e1.mkv')).toBe('…/Season 1/e1.mkv');
		expect(shortPath('D:\\TV\\Show\\e1.mkv')).toBe('…/Show/e1.mkv');
		expect(issuesPath({ group: 'naming', search: ' a&b ', offset: 50 })).toBe(
			'/api/admin/library-health?status=open&group=naming&search=a%26b&limit=50&offset=50'
		);
		expect(mergeKindOf('duplicate_movie')).toBe('movie');
		expect(mergeKindOf('same_file')).toBeNull();
		expect(healthErrorKey(new AdminApiError(409, 'plan_stale'))).toBe(
			'library_health.error.plan_stale'
		);
		expect(healthErrorKey(new AdminApiError(500, 'something_new'))).toBe(
			'library_health.error.failed'
		);
	});
});

describe('LibraryHealthSection', () => {
	it('counts, opens the first group with something in it and lists it', async () => {
		render(LibraryHealthSection, { props: { token: 't' } });
		const list = await screen.findByTestId('health-list-duplicates');
		expect(screen.getByTestId('health-open').textContent).toBe('1');
		expect(within(list).getByText('/tv/Na Ratunek 112')).toBeTruthy();
		expect(calls.some((c) => c.path.includes('group=naming'))).toBe(false);
	});

	it('says what a doubtful match and a wrong id in a name are of', async () => {
		const found = { matched_title: 'Madelief', matched_year: 1994, ids: { tvdb: '319295' } };
		issues = [
			{
				...duplicate,
				id: 'd1',
				kind: 'doubtful_match',
				confidence: 'medium',
				title: 'Złomowisko PL',
				details: { ...found, asked_title: 'Złomowisko PL', year: 2015, series: true, path: '/tv/a' }
			},
			{
				...duplicate,
				id: 'd2',
				kind: 'wrong_name_id',
				confidence: 'medium',
				title: 'Złomowisko PL',
				details: { ...found, wrong_ids: { tmdb: '319295' }, path: '/tv/b' }
			}
		];
		render(LibraryHealthSection, { props: { token: 't' } });
		const list = await screen.findByTestId('health-list-duplicates');
		const [doubtful, wrong] = within(list).getAllByRole('listitem');
		expect(doubtful.textContent).toContain('Madelief (1994)');
		expect(doubtful.textContent).toContain('Złomowisko PL (2015)');
		expect(within(doubtful).getAllByRole('button')).toHaveLength(3);
		expect(wrong.textContent).toContain('TMDB 319295');
		expect(wrong.textContent).toContain('TheTVDB 319295');
		// Nothing to match by hand: the name on the disk is wrong.
		expect(within(wrong).getAllByRole('button')).toHaveLength(1);
	});

	it('merges exactly what was previewed, into the one chosen', async () => {
		render(LibraryHealthSection, { props: { token: 't' } });
		await fireEvent.click(await screen.findByTestId('merge'));
		const dialog = await screen.findByTestId('merge-preview');
		await waitFor(() => expect(within(dialog).getAllByRole('radio').length).toBeGreaterThan(3));
		// Two series cannot be taken apart again: said before, not after.
		expect(screen.getByTestId('merge-reversible').textContent).toMatch(/nie da się|cannot/i);
		const targets = within(dialog)
			.getAllByRole('radio')
			.filter((r) => r.getAttribute('name') === 'merge-target');
		await fireEvent.click(targets[1]);
		await waitFor(() =>
			expect(sent('/merge-preview').at(-1)?.body).toMatchObject({
				target: B,
				ids: [A, B],
				second_file: 'version'
			})
		);
		expect(sent('/merge')).toHaveLength(0);
		const confirm = screen.getByTestId('merge-confirm') as HTMLButtonElement;
		await waitFor(() => expect(confirm.disabled).toBe(false));
		await fireEvent.click(confirm);
		await waitFor(() => expect(sent('/merge')).toHaveLength(1));
		expect(sent('/merge')[0].body).toMatchObject({
			plan_id: 'plan-2',
			request: { kind: 'series', target: B, ids: [A, B] }
		});
		await waitFor(() => expect(screen.queryByTestId('merge-preview')).toBeNull());
	});

	it('can leave one of three out', async () => {
		const third = {
			id: 'c',
			item_id: null,
			title: 'Na ratunek',
			files: 1,
			path: '/tv/x',
			size: null,
			height: null
		};
		issues = [
			{
				...duplicate,
				details: { ...duplicate.details, members: [...duplicate.details.members, third] }
			}
		];
		const base = globalThis.fetch as unknown as (i: string, o?: RequestInit) => Promise<Response>;
		vi.stubGlobal('fetch', async (input: string, init?: RequestInit) => {
			const response = await base(input, init);
			if (!String(input).endsWith('/merge-preview')) return response;
			const { ids } = JSON.parse(String(init?.body)) as { ids: string[] };
			const members = [...preview.members, { ...preview.members[1], ...third }].filter((m) =>
				ids.includes(m.id)
			);
			return new Response(JSON.stringify({ ...preview, members }), { status: 200 });
		});
		render(LibraryHealthSection, { props: { token: 't' } });
		await fireEvent.click(await screen.findByTestId('merge'));
		const skip = await screen.findAllByTestId('merge-skip');
		expect(skip).toHaveLength(2);
		await fireEvent.click(skip[1]);
		await waitFor(() => expect(sent('/merge-preview').at(-1)?.body).toMatchObject({ ids: [A, B] }));
		// Two are left: neither can go.
		await waitFor(() => expect(screen.queryAllByTestId('merge-skip')).toHaveLength(0));
	});

	it('merges all only after the word that no copy is wanted', async () => {
		render(LibraryHealthSection, { props: { token: 't' } });
		await fireEvent.click(await screen.findByTestId('merge-all'));
		const warning = await screen.findByTestId('no-backup');
		expect(warning.textContent).toContain('pg_dump');
		const confirm = screen.getByTestId('merge-all-confirm') as HTMLButtonElement;
		expect(confirm.disabled).toBe(true);
		await fireEvent.click(within(warning).getByRole('checkbox'));
		await waitFor(() => expect(confirm.disabled).toBe(false));
		await fireEvent.click(confirm);
		await screen.findByTestId('merge-all-done');
		expect(sent('/merge-all')[0].body).toEqual({
			ids: ['i1'],
			second_file: 'version',
			without_backup: true
		});
	});

	it('asks for a word when the copy fails', async () => {
		overview = { ...overview, can_back_up: true };
		const base = globalThis.fetch as unknown as (i: string, o?: RequestInit) => Promise<Response>;
		vi.stubGlobal('fetch', async (input: string, init?: RequestInit) => {
			const body = init?.body
				? (JSON.parse(String(init.body)) as { without_backup?: boolean })
				: {};
			const response = await base(input, init);
			return String(input).endsWith('/merge-all') && !body.without_backup
				? new Response(JSON.stringify({ error_code: 'backup_failed' }), { status: 409 })
				: response;
		});
		render(LibraryHealthSection, { props: { token: 't' } });
		await fireEvent.click(await screen.findByTestId('merge-all'));
		const confirm = screen.getByTestId('merge-all-confirm') as HTMLButtonElement;
		await waitFor(() => expect(confirm.disabled).toBe(false));
		expect(screen.queryByTestId('no-backup')).toBeNull();
		await fireEvent.click(confirm);
		const warning = await screen.findByTestId('no-backup');
		expect(confirm.disabled).toBe(true);
		await fireEvent.click(within(warning).getByRole('checkbox'));
		await fireEvent.click(confirm);
		await screen.findByTestId('merge-all-done');
	});

	it('hides for good and shows again', async () => {
		render(LibraryHealthSection, { props: { token: 't' } });
		await fireEvent.click(await screen.findByTestId('hide'));
		await waitFor(() => expect(sent('/ignore')[0]?.body).toEqual({ ids: ['i1'] }));
		overview = {
			...overview,
			open: 0,
			ignored: 1,
			certain_duplicates: 0,
			groups: { duplicates: 0 }
		};
		issues = [{ ...duplicate, status: 'ignored', ignored_by_name: 'admin' }];
		await fireEvent.click(screen.getByTestId('health-recheck'));
		const hidden = await waitFor(() => {
			const node = document.querySelector('[data-group="ignored"] button');
			expect(node).not.toBeNull();
			return node as HTMLElement;
		});
		await fireEvent.click(hidden);
		const list = await screen.findByTestId('health-list-ignored');
		await fireEvent.click(within(list).getByRole('button'));
		await waitFor(() => expect(sent('/unignore')[0]?.body).toEqual({ ids: ['i1'] }));
	});

	it('says so when there is nothing, and when the server fails', async () => {
		overview = { ...overview, open: 0, certain_duplicates: 0, groups: { duplicates: 0 } };
		const view = render(LibraryHealthSection, { props: { token: 't' } });
		await screen.findByTestId('health-none');
		view.unmount();
		vi.stubGlobal(
			'fetch',
			vi.fn(async () => new Response('{}', { status: 500 }))
		);
		render(LibraryHealthSection, { props: { token: 't' } });
		expect(await screen.findByRole('alert')).toBeTruthy();
	});
});

describe('VersionPicker', () => {
	it('offers the files of a film and hands over the one picked', async () => {
		const onpick = vi.fn();
		render(VersionPicker, { props: { itemId: A, token: 't', admin: false, onpick } });
		const radios = await screen.findAllByRole('radio');
		expect((radios[0] as HTMLInputElement).checked).toBe(true);
		await fireEvent.click(radios[1]);
		expect(onpick).toHaveBeenCalledWith(B);
		expect(screen.queryByTestId('split-version')).toBeNull();
	});

	it('lets an administrator take them apart', async () => {
		const onpick = vi.fn();
		render(VersionPicker, { props: { itemId: A, token: 't', admin: true, onpick } });
		await fireEvent.click(await screen.findByTestId('split-version'));
		await waitFor(() => expect(sent(`/split/${B}`)).toHaveLength(1));
		await waitFor(() => expect(onpick).toHaveBeenCalledWith(A));
	});
});
