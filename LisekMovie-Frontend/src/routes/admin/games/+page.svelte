<!--
  Faza 38 — the games panel: each game on or off, its leaderboard, a daily
  limit of games per player; Lisie Oko's rules (levels, points, daily set)
  and frame coverage; every player's scores (filters, sorting, removing,
  restoring, resetting, CSV) and the log of what administrators did.
  Faza 40: achievements — each one or a whole category on or off, grace
  days in streaks, a player's achievements (view, reset with a confirmation
  word, logged) and the backfill from past games.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide, buildAuthHeader } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import { formatDateTime } from '$lib/stats/format';
	import { imageUrl } from '$lib/media/api';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import { call } from '$lib/games/engine/api';
	import {
		achievementName,
		errorText,
		formatNumber,
		levelLabel,
		modeLabel
	} from '$lib/games/ui/labels';
	import type { components } from '$lib/api/schema';

	type S = components['schemas'];
	type Game = S['Game'];
	type Coverage = {
		libraries: S['LibraryCoverage'][];
		movies: number;
		series: number;
		frames: number;
	};
	type ScoreRow = S['AdminScoreEntry'];
	type LogRow = S['GameLogEntry'];
	type AchAdmin = S['AdminAchievementsResponse'];
	type PlayerAch = S['PlayerAchievements'];
	type Account = { id: string; username: string };
	type Level = { area: number; points: number; series_mode: string; full_identification: boolean };
	type EyeConfig = {
		easy: Level;
		medium: Level;
		hard: Level;
		very_hard: Level;
		excluded_libraries: string[];
		daily_mix: string[];
		max_attempts: number;
		zoom_penalty_percent: number;
		attempt_penalty_percent: number;
		fast_seconds: number;
		speed_bonus_percent: number;
		combo_percent: number;
		combo_max_percent: number;
		series_title_percent: number;
		series_season_percent: number;
		series_episode_percent: number;
		timed_seconds: number;
		choices_penalty_percent: number;
		suggest_concerts: boolean;
		[key: string]: unknown;
	};

	const LEVELS = ['easy', 'medium', 'hard', 'very_hard'] as const;
	const NUMBERS = [
		'max_attempts',
		'zoom_penalty_percent',
		'attempt_penalty_percent',
		'fast_seconds',
		'speed_bonus_percent',
		'combo_percent',
		'combo_max_percent',
		'series_title_percent',
		'series_season_percent',
		'series_episode_percent',
		'timed_seconds',
		'choices_penalty_percent'
	] as const;
	const SORTS = ['score', 'score_asc', 'recent', 'oldest', 'user', 'duration'];
	const PAGE = 50;

	let token = $state('');
	let games = $state<Game[]>([]);
	let failed = $state(false);
	let busy = $state(false);
	let eye = $state<EyeConfig | null>(null);
	let eyeDirty = $state(false);
	let coverage = $state<Coverage | null>(null);

	// Scores.
	let filter = $state({
		game: '',
		difficulty: '',
		mode: '',
		removed: false,
		verified: '',
		sort: 'score',
		user: '',
		userName: ''
	});
	let offset = $state(0);
	let rows = $state<ScoreRow[]>([]);
	let total = $state(0);
	let log = $state<LogRow[]>([]);

	// Reset modal.
	let resetOpen = $state(false);
	let resetWord = $state('');

	// Achievements.
	let ach = $state<AchAdmin | null>(null);
	let achCategory = $state('flappy');
	let accounts = $state<Account[]>([]);
	let player = $state('');
	let playerAch = $state<PlayerAch | null>(null);
	let achResetOpen = $state(false);
	let achResetWord = $state('');
	const accountName = $derived(accounts.find((a) => a.id === player)?.username ?? '');

	const selectedGame = $derived(games.find((g) => g.game_key === filter.game));
	const levelOptions = $derived(
		filter.game === 'lisie-oko'
			? ['daily', ...LEVELS]
			: filter.game
				? ['easy', 'normal', 'hard', 'nightmare']
				: []
	);
	const modeOptions = $derived(
		filter.game === 'lisie-oko'
			? ['daily', 'training', 'timed']
			: filter.game === 'dlugi-lis'
				? ['classic', 'nowalls', 'obstacles', 'marathon', 'timed']
				: filter.game === 'flappy-fox'
					? ['classic', 'extended']
					: []
	);

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void loadGames();
		void loadCoverage();
		void loadScores();
		void loadLog();
		void loadAchievements();
		call<Account[]>(token, '/api/admin/users')
			.then((list) => (accounts = list))
			.catch(() => (accounts = []));
	});

	async function loadAchievements() {
		try {
			ach = await call<AchAdmin>(token, '/api/admin/games/achievements');
		} catch {
			ach = null;
		}
	}

	async function achSwitch(scope: string, enabled: boolean, value: number | null = null) {
		busy = true;
		try {
			await call(token, '/api/admin/games/achievements', 'PUT', { scope, enabled, value });
			showToast('success', t('games.admin.ach.saved'));
			void loadAchievements();
			void loadLog();
		} catch (e) {
			problem(e);
		} finally {
			busy = false;
		}
	}

	async function loadPlayer() {
		playerAch = null;
		if (!player) return;
		try {
			playerAch = await call<PlayerAch>(token, `/api/admin/games/achievements/players/${player}`);
		} catch (e) {
			problem(e);
		}
	}

	async function doAchReset(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			const r = await call<{ removed: number }>(
				token,
				`/api/admin/games/achievements/players/${player}/reset`,
				'POST',
				{ confirm: achResetWord }
			);
			showToast('success', t('games.admin.ach.reset_done', { count: r.removed }));
			achResetOpen = false;
			achResetWord = '';
			void loadPlayer();
			void loadAchievements();
			void loadLog();
		} catch (err) {
			problem(err);
		} finally {
			busy = false;
		}
	}

	async function backfill() {
		busy = true;
		try {
			await call(token, '/api/admin/games/achievements/backfill', 'POST');
			showToast('success', t('games.admin.ach.backfill_started'));
			setTimeout(() => void loadAchievements(), 1500);
			void loadLog();
		} catch (e) {
			problem(e);
		} finally {
			busy = false;
		}
	}

	function problem(e: unknown) {
		showToast('error', errorText(e, 'games.admin.failed'));
	}

	async function loadGames() {
		try {
			games = await call<Game[]>(token, '/api/admin/games');
			const g = games.find((x) => x.game_key === 'lisie-oko');
			eye = g ? ($state.snapshot(g.settings) as unknown as EyeConfig) : null;
			eyeDirty = false;
			failed = false;
		} catch {
			failed = true;
		}
	}

	async function loadCoverage() {
		try {
			coverage = await call<Coverage>(token, '/api/admin/games/lisie-oko/coverage');
		} catch {
			coverage = null;
		}
	}

	async function save(
		g: Game,
		patch: Partial<{
			enabled: boolean;
			leaderboard_enabled: boolean;
			daily_limit: number | null;
			settings: unknown;
		}>
	) {
		busy = true;
		const limit = 'daily_limit' in patch ? patch.daily_limit : g.daily_limit;
		try {
			await call(token, `/api/admin/games/${encodeURIComponent(g.game_key)}`, 'PUT', {
				enabled: patch.enabled ?? g.enabled,
				leaderboard_enabled: patch.leaderboard_enabled ?? g.leaderboard_enabled,
				daily_limit: limit ?? null,
				clear_daily_limit: !limit,
				settings: patch.settings ?? null
			});
			await loadGames();
			window.dispatchEvent(new Event('lisek-games-changed'));
			showToast('success', t('games.admin.saved'));
			void loadLog();
		} catch (e) {
			problem(e);
		} finally {
			busy = false;
		}
	}

	function saveEye() {
		const g = games.find((x) => x.game_key === 'lisie-oko');
		if (g && eye) void save(g, { settings: $state.snapshot(eye) });
	}

	function toggleExcluded(id: string) {
		if (!eye) return;
		eye.excluded_libraries = eye.excluded_libraries.includes(id)
			? eye.excluded_libraries.filter((x) => x !== id)
			: [...eye.excluded_libraries, id];
		eyeDirty = true;
	}

	async function rescan() {
		try {
			await call(token, '/api/admin/games/lisie-oko/rescan', 'POST');
			showToast('success', t('games.admin.rescan_started'));
			void loadLog();
		} catch (e) {
			problem(e);
		}
	}

	function scoreQuery(extra: Record<string, string> = {}) {
		const q: Record<string, string> = { sort: filter.sort };
		if (filter.game) q.game = filter.game;
		if (filter.difficulty) q.difficulty = filter.difficulty;
		if (filter.mode) q.mode = filter.mode;
		if (filter.user) q.users = filter.user;
		if (filter.removed) q.removed = 'true';
		if (filter.verified) q.verified = filter.verified;
		return new URLSearchParams({ ...q, ...extra }).toString();
	}

	async function loadScores() {
		try {
			const r = await call<S['AdminScoresResponse']>(
				token,
				`/api/admin/games/scores?${scoreQuery({ limit: String(PAGE), offset: String(offset) })}`
			);
			rows = r.rows;
			total = r.total;
		} catch (e) {
			problem(e);
		}
	}

	function refilter() {
		offset = 0;
		void loadScores();
	}

	function byUser(row: ScoreRow) {
		filter.user = row.user_id;
		filter.userName = row.username;
		refilter();
	}

	async function remove(row: ScoreRow) {
		try {
			await call(token, `/api/admin/games/scores/${row.id}`, 'DELETE');
			showToast('success', t('games.admin.removed'));
			void loadScores();
			void loadLog();
		} catch (e) {
			problem(e);
		}
	}

	async function restore(body: { id?: string; batch?: string }) {
		try {
			const r = await call<{ restored: number }>(
				token,
				'/api/admin/games/scores/restore',
				'POST',
				body
			);
			showToast('success', t('games.admin.restored', { count: r.restored }));
			void loadScores();
			void loadLog();
		} catch (e) {
			problem(e);
		}
	}

	async function doReset(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			const r = await call<{ removed: number }>(token, '/api/admin/games/reset', 'POST', {
				user: filter.user || null,
				game: filter.game || null,
				difficulty: filter.difficulty || null,
				mode: filter.mode || null,
				confirm: resetWord
			});
			showToast('success', t('games.admin.reset_done', { count: r.removed }));
			resetOpen = false;
			resetWord = '';
			void loadScores();
			void loadLog();
		} catch (err) {
			problem(err);
		} finally {
			busy = false;
		}
	}

	async function csv() {
		try {
			const r = await fetch(
				`/api/admin/games/scores?${scoreQuery({ format: 'csv', limit: '100000' })}`,
				{ headers: buildAuthHeader(token) }
			);
			if (!r.ok) throw new Error();
			const a = document.createElement('a');
			a.href = URL.createObjectURL(await r.blob());
			a.download = 'lisek-games-scores.csv';
			a.click();
			setTimeout(() => URL.revokeObjectURL(a.href), 2000);
		} catch {
			showToast('error', t('games.admin.failed'));
		}
	}

	async function loadLog() {
		try {
			log = await call<LogRow[]>(token, '/api/admin/games/log');
		} catch {
			log = [];
		}
	}

	const batchOf = (row: LogRow) =>
		(row.detail as Record<string, unknown>)?.batch as string | undefined;
	const gameName = (key: string) => t(`games.names.${key.replace('-', '_')}`);
	const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;
</script>

<svelte:head><title>{t('games.admin.title')} · LisekMovie</title></svelte:head>

<main class="mx-auto max-w-6xl px-4 py-8 text-white">
	<h1 class="mb-6 flex items-center gap-2 text-2xl font-semibold">
		<Icon name="gamepad" class="size-6 shrink-0 text-gold" />{t('games.admin.title')}
	</h1>
	{#if failed}<p role="alert" class="mb-4 text-red-300">{t('games.admin.failed')}</p>{/if}

	<section class="panel" aria-labelledby="g-list">
		<h2 id="g-list">{t('games.admin.games')}</h2>
		<div class="flex flex-col gap-3">
			{#each games as g (g.game_key)}
				<div
					class="flex flex-wrap items-center gap-4 rounded-lg bg-white/5 p-4"
					data-testid="admin-game-{g.game_key}"
				>
					<span class="min-w-40 flex-1 font-medium">{gameName(g.game_key)}</span>
					<label class="check"
						><input
							type="checkbox"
							checked={g.enabled}
							disabled={busy}
							onchange={(e) => save(g, { enabled: e.currentTarget.checked })}
						/>{t('games.admin.enabled')}</label
					>
					<label class="check"
						><input
							type="checkbox"
							checked={g.leaderboard_enabled}
							disabled={busy}
							onchange={(e) => save(g, { leaderboard_enabled: e.currentTarget.checked })}
						/>{t('games.admin.leaderboard')}</label
					>
					<label class="check">
						{t('games.admin.daily_limit')}
						<input
							type="number"
							min="0"
							max="1000"
							class="inp w-20"
							value={g.daily_limit ?? 0}
							disabled={busy}
							onchange={(e) => save(g, { daily_limit: Number(e.currentTarget.value) || null })}
						/>
					</label>
				</div>
			{/each}
		</div>
		<p class="hint">{t('games.admin.daily_limit_hint')}</p>
	</section>

	{#if eye}
		<section class="panel" aria-labelledby="g-eye">
			<h2 id="g-eye">{t('games.names.lisie_oko')}</h2>
			{#if coverage}
				<p class="mb-3 text-sm text-neutral-300" data-testid="eye-coverage">
					{t('games.admin.coverage', {
						movies: coverage.movies,
						series: coverage.series,
						frames: coverage.frames
					})}
				</p>
				<div class="overflow-x-auto">
					<table class="tbl">
						<thead
							><tr
								><th>{t('games.admin.library')}</th><th>{t('games.admin.movies')}</th><th
									>{t('games.admin.series')}</th
								><th>{t('games.admin.frames')}</th><th>{t('games.admin.no_trickplay')}</th><th
									>{t('games.admin.use')}</th
								></tr
							></thead
						>
						<tbody>
							{#each coverage.libraries as l (l.library_id)}
								<tr>
									<td>{l.name}</td><td>{l.movies}</td><td>{l.series}</td><td>{l.frames}</td><td
										>{l.without_trickplay}</td
									>
									<td
										><input
											type="checkbox"
											aria-label={t('games.admin.use_library', { name: l.name })}
											checked={!eye.excluded_libraries.includes(l.library_id)}
											onchange={() => toggleExcluded(l.library_id)}
										/></td
									>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
				<button type="button" class="btn mt-3" onclick={rescan}
					><Icon name="refresh" class="size-4" />{t('games.admin.rescan')}</button
				>
			{/if}

			<h3 class="mt-6 mb-2 font-semibold">{t('games.admin.levels')}</h3>
			<div class="overflow-x-auto">
				<table class="tbl">
					<thead
						><tr
							><th></th><th>{t('games.admin.area')}</th><th>{t('games.admin.points')}</th><th
								>{t('games.admin.series_mode')}</th
							><th>{t('games.admin.full_id')}</th></tr
						></thead
					>
					<tbody>
						{#each LEVELS as l (l)}
							<tr>
								<td>{levelLabel('lisie-oko', l)}</td>
								<td
									><input
										type="number"
										class="inp w-20"
										min="0.05"
										max="1"
										step="0.05"
										bind:value={eye[l].area}
										oninput={() => (eyeDirty = true)}
									/></td
								>
								<td
									><input
										type="number"
										class="inp w-24"
										min="1"
										max="10000"
										bind:value={eye[l].points}
										oninput={() => (eyeDirty = true)}
									/></td
								>
								<td>
									<select
										class="inp"
										bind:value={eye[l].series_mode}
										onchange={() => (eyeDirty = true)}
									>
										{#each ['title', 'season', 'episode'] as m (m)}<option value={m}
												>{t(`games.admin.series_modes.${m}`)}</option
											>{/each}
									</select>
								</td>
								<td
									><input
										type="checkbox"
										bind:checked={eye[l].full_identification}
										onchange={() => (eyeDirty = true)}
									/></td
								>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
			<p class="hint">{t('games.admin.area_hint')}</p>

			<h3 class="mt-6 mb-2 font-semibold">{t('games.admin.scoring')}</h3>
			<div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
				{#each NUMBERS as k (k)}
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t(`games.admin.cfg.${k}`)}
						<input
							type="number"
							class="inp"
							min="0"
							max="1000"
							bind:value={eye[k]}
							oninput={() => (eyeDirty = true)}
						/>
					</label>
				{/each}
				<label class="flex flex-col gap-1 text-sm text-neutral-300">
					{t('games.admin.cfg.daily_mix')}
					<input
						class="inp"
						value={eye.daily_mix.join(', ')}
						onchange={(e) => {
							if (!eye) return;
							eye.daily_mix = e.currentTarget.value
								.split(',')
								.map((x) => x.trim())
								.filter((x) => (LEVELS as readonly string[]).includes(x));
							eyeDirty = true;
						}}
					/>
				</label>
				<label class="check"
					><input
						type="checkbox"
						bind:checked={eye.suggest_concerts}
						onchange={() => (eyeDirty = true)}
					/>{t('games.admin.cfg.suggest_concerts')}</label
				>
			</div>
			<p class="hint">{t('games.admin.daily_mix_hint')}</p>
			<div class="mt-4 flex gap-2">
				<button type="button" class="btn-gold" disabled={!eyeDirty || busy} onclick={saveEye}
					>{t('games.admin.save')}</button
				>
				<button type="button" class="btn" disabled={!eyeDirty || busy} onclick={loadGames}
					>{t('games.admin.discard')}</button
				>
			</div>
		</section>
	{/if}

	<section class="panel" aria-labelledby="g-scores">
		<h2 id="g-scores">{t('games.admin.scores')}</h2>
		<div class="mb-3 flex flex-wrap items-end gap-3 text-sm">
			<label class="flex flex-col gap-1"
				>{t('games.admin.game')}
				<select
					class="inp"
					bind:value={filter.game}
					onchange={() => {
						filter.difficulty = '';
						filter.mode = '';
						refilter();
					}}
				>
					<option value="">{t('games.admin.all')}</option>
					{#each games as g (g.game_key)}<option value={g.game_key}>{gameName(g.game_key)}</option
						>{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1"
				>{t('games.difficulty')}
				<select
					class="inp"
					bind:value={filter.difficulty}
					onchange={refilter}
					disabled={!selectedGame}
				>
					<option value="">{t('games.admin.all')}</option>
					{#each levelOptions as l (l)}<option value={l}>{levelLabel(filter.game, l)}</option
						>{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1"
				>{t('games.mode')}
				<select class="inp" bind:value={filter.mode} onchange={refilter} disabled={!selectedGame}>
					<option value="">{t('games.admin.all')}</option>
					{#each modeOptions as m (m)}<option value={m}>{modeLabel(filter.game, m)}</option>{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1"
				>{t('games.admin.sort')}
				<select class="inp" bind:value={filter.sort} onchange={refilter}>
					{#each SORTS as s (s)}<option value={s}>{t(`games.admin.sorts.${s}`)}</option>{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1"
				>{t('games.verified')}
				<select class="inp" bind:value={filter.verified} onchange={refilter}>
					<option value="">{t('games.admin.all')}</option>
					<option value="true">{t('games.eye.yes')}</option>
					<option value="false">{t('games.eye.no')}</option>
				</select>
			</label>
			<label class="check"
				><input type="checkbox" bind:checked={filter.removed} onchange={refilter} />{t(
					'games.admin.show_removed'
				)}</label
			>
			{#if filter.user}
				<button
					type="button"
					class="btn"
					onclick={() => {
						filter.user = '';
						filter.userName = '';
						refilter();
					}}><Icon name="close" class="size-4" />{filter.userName}</button
				>
			{/if}
			<span class="ml-auto flex gap-2">
				<button type="button" class="btn" onclick={csv}
					><Icon name="download" class="size-4" />{t('games.admin.csv')}</button
				>
				<button type="button" class="btn danger" onclick={() => (resetOpen = true)}
					><Icon name="trash" class="size-4" />{t('games.admin.reset')}</button
				>
			</span>
		</div>
		<div class="overflow-x-auto">
			<table class="tbl" data-testid="admin-scores">
				<thead
					><tr
						><th>{t('games.admin.player')}</th><th>{t('games.admin.game')}</th><th
							>{t('games.difficulty')}</th
						><th>{t('games.mode')}</th><th>{t('games.admin.score')}</th><th
							>{t('games.admin.duration')}</th
						><th>{t('games.admin.when')}</th><th></th></tr
					></thead
				>
				<tbody>
					{#each rows as r (r.id)}
						<tr class={r.removed_at ? 'opacity-50' : ''}>
							<td>
								<button
									type="button"
									class="flex items-center gap-2 hover:text-gold"
									onclick={() => byUser(r)}
									title={t('games.admin.only_player')}
								>
									{#if r.avatar_url}<img
											src={imageUrl(r.avatar_url, token)}
											alt=""
											class="size-6 rounded-full object-cover"
										/>{:else}<Icon name="user" class="size-6 text-neutral-500" />{/if}
									{r.username}
								</button>
							</td>
							<td>{gameName(r.game_key)}</td>
							<td>{levelLabel(r.game_key, r.difficulty)}</td>
							<td>{modeLabel(r.game_key, r.mode)}</td>
							<td class="font-semibold tabular-nums"
								>{r.score}{#if !r.verified}<span class="ml-1 text-xs text-amber-300"
										>{t('games.admin.unverified')}</span
									>{/if}</td
							>
							<td class="tabular-nums">{seconds(r.duration_ms)}</td>
							<td>{formatDateTime(r.achieved_at)}</td>
							<td>
								{#if r.removed_at}
									<button type="button" class="text-gold" onclick={() => restore({ id: r.id })}
										>{t('games.admin.restore')}</button
									>
								{:else}
									<button
										type="button"
										class="text-red-300"
										aria-label={t('games.admin.remove')}
										onclick={() => remove(r)}><Icon name="trash" class="size-4" /></button
									>
								{/if}
							</td>
						</tr>
					{:else}
						<tr><td colspan="8" class="text-neutral-400">{t('games.admin.no_scores')}</td></tr>
					{/each}
				</tbody>
			</table>
		</div>
		<div class="mt-3 flex items-center gap-3 text-sm">
			<button
				type="button"
				class="btn"
				disabled={offset === 0}
				onclick={() => {
					offset = Math.max(0, offset - PAGE);
					void loadScores();
				}}><Icon name="previous" class="size-4" /></button
			>
			<span
				>{t('games.admin.page', {
					from: total ? offset + 1 : 0,
					to: Math.min(offset + PAGE, total),
					total
				})}</span
			>
			<button
				type="button"
				class="btn"
				disabled={offset + PAGE >= total}
				onclick={() => {
					offset += PAGE;
					void loadScores();
				}}><Icon name="next" class="size-4" /></button
			>
		</div>
	</section>

	{#if ach}
		{@const a = ach}
		<section class="panel" aria-labelledby="g-ach" data-testid="admin-achievements">
			<h2 id="g-ach">{t('games.admin.ach.title')}</h2>
			<p class="hint mb-3">{t('games.admin.ach.hint')}</p>
			<div class="mb-3 flex flex-wrap gap-2" role="tablist">
				{#each a.categories as c (c.category)}
					<button
						type="button"
						role="tab"
						aria-selected={achCategory === c.category}
						class="btn {achCategory === c.category ? 'sel' : ''} {c.enabled ? '' : 'off'}"
						onclick={() => (achCategory = c.category)}
						data-testid="ach-tab-{c.category}"
						>{t(`games.achievements.categories.${c.category}`)}</button
					>
				{/each}
			</div>
			{#each a.categories.filter((c) => c.category === achCategory) as c (c.category)}
				<label class="check mb-2"
					><input
						type="checkbox"
						checked={c.enabled}
						disabled={busy}
						data-testid="ach-category-switch"
						onchange={(e) => achSwitch(`c:${c.category}`, e.currentTarget.checked)}
					/>{t('games.admin.ach.category_on')}</label
				>
			{/each}
			<div class="overflow-x-auto">
				<table class="tbl">
					<thead
						><tr
							><th>{t('games.stats.achievement')}</th><th>{t('games.admin.ach.holders')}</th><th
								>{t('games.achievements.rarity_label')}</th
							><th>{t('games.admin.ach.achievement_on')}</th></tr
						></thead
					>
					<tbody>
						{#each a.achievements.filter((x) => x.category === achCategory) as x (x.key)}
							<tr data-testid="admin-ach-{x.key}">
								<td
									><GameIcon name={x.icon} class="mr-1 inline size-4 text-gold" />{achievementName(
										x.key
									)}
									<span class="text-xs text-neutral-400"
										>{t(`games.achievements.tiers.${x.tier}`)}{x.secret
											? ` · ${t('games.achievements.secret_name')}`
											: ''}</span
									></td
								>
								<td class="tabular-nums">{formatNumber(x.holders)}</td>
								<td class="tabular-nums"
									>{x.rarity == null ? '–' : `${formatNumber(Math.round(x.rarity * 10) / 10)}%`}</td
								>
								<td
									><input
										type="checkbox"
										checked={x.enabled}
										disabled={busy}
										aria-label={t('games.admin.ach.achievement_on')}
										onchange={(e) => achSwitch(`a:${x.key}`, e.currentTarget.checked)}
									/></td
								>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
			<label class="check mt-4">
				{t('games.admin.ach.grace')}
				<input
					type="number"
					min="0"
					max="5"
					class="inp w-20"
					value={a.grace_per_30}
					disabled={busy}
					data-testid="ach-grace"
					onchange={(e) =>
						achSwitch(
							'o:grace_per_30',
							true,
							Math.max(0, Math.min(5, Number(e.currentTarget.value) || 0))
						)}
				/>
			</label>
			<p class="hint">{t('games.admin.ach.grace_hint')}</p>

			<h3 class="mt-5 font-semibold">{t('games.admin.ach.backfill')}</h3>
			<p class="text-sm text-neutral-300" data-testid="ach-backfill">
				{#if !a.backfill}
					{t('games.admin.ach.backfill_never')}
				{:else if a.backfill.finished_at}
					{t('games.admin.ach.backfill_done', {
						when: formatDateTime(a.backfill.finished_at),
						users: formatNumber(a.backfill.users),
						unlocked: formatNumber(a.backfill.unlocked)
					})}
				{:else}
					{t('games.admin.ach.backfill_running', {
						when: formatDateTime(a.backfill.started_at),
						users: formatNumber(a.backfill.users)
					})}
				{/if}
			</p>
			<p class="hint">{t('games.admin.ach.backfill_hint')}</p>
			<button type="button" class="btn mt-2" disabled={busy} onclick={backfill}
				><Icon name="refresh" class="size-4" />{t('games.admin.ach.backfill_run')}</button
			>

			<h3 class="mt-5 font-semibold">{t('games.admin.ach.player')}</h3>
			<div class="mt-2 flex flex-wrap items-center gap-2">
				<select
					class="inp"
					bind:value={player}
					onchange={loadPlayer}
					aria-label={t('games.admin.ach.player_pick')}
					data-testid="ach-player"
				>
					<option value="">{t('games.admin.ach.player_pick')}</option>
					{#each accounts as u (u.id)}<option value={u.id}>{u.username}</option>{/each}
				</select>
				{#if player && playerAch?.achievements.length}
					<button
						type="button"
						class="btn danger"
						onclick={() => (achResetOpen = true)}
						data-testid="ach-player-reset">{t('games.admin.ach.reset')}</button
					>
				{/if}
			</div>
			{#if playerAch}
				{#if playerAch.achievements.length}
					<ul class="mt-3 grid gap-1 text-sm sm:grid-cols-2" data-testid="ach-player-list">
						{#each playerAch.achievements as u (u.achievement)}
							<li class="flex items-center gap-2">
								<span class="flex-1 truncate">{achievementName(u.achievement)}</span>
								<span class="text-xs text-neutral-400 tabular-nums"
									>{formatDateTime(u.unlocked_at)} · {t(`games.admin.ach.source_${u.source}`)}</span
								>
							</li>
						{/each}
					</ul>
				{:else}
					<p class="mt-2 text-sm text-neutral-400">{t('games.admin.ach.player_empty')}</p>
				{/if}
			{/if}
		</section>
	{/if}

	<section class="panel" aria-labelledby="g-log">
		<h2 id="g-log">{t('games.admin.log')}</h2>
		<ul class="flex flex-col gap-1 text-sm">
			{#each log as l (l.id)}
				{@const batch = batchOf(l)}
				<li class="flex flex-wrap items-center gap-2 border-b border-white/5 py-1.5">
					<span class="text-neutral-400 tabular-nums">{formatDateTime(l.at)}</span>
					<span class="font-medium">{l.admin ?? t('games.admin.system')}</span>
					<span>{t(`games.admin.actions.${l.action}`)}</span>
					<code class="truncate text-xs text-neutral-400">{JSON.stringify(l.detail)}</code>
					{#if batch && l.action === 'reset'}
						<button type="button" class="ml-auto text-gold" onclick={() => restore({ batch })}
							>{t('games.admin.restore_batch')}</button
						>
					{/if}
				</li>
			{:else}
				<li class="text-neutral-400">{t('games.admin.log_empty')}</li>
			{/each}
		</ul>
	</section>
</main>

{#if resetOpen}
	<Modal
		title={t('games.admin.reset')}
		size="sm"
		onclose={() => (resetOpen = false)}
		{busy}
		onsubmit={doReset}
	>
		<p class="text-sm text-neutral-300">
			{t('games.admin.reset_scope', {
				game: filter.game ? gameName(filter.game) : t('games.admin.all'),
				player: filter.userName || t('games.admin.everyone')
			})}
		</p>
		<p class="mt-3 text-sm text-neutral-300">
			{t('games.settings.reset_warning', { word: t('games.settings.confirm_word') })}
		</p>
		<input
			class="inp mt-2 w-full"
			bind:value={resetWord}
			autocomplete="off"
			aria-label={t('games.settings.reset_word')}
		/>
		<p class="hint">{t('games.admin.reset_hint')}</p>
		{#snippet footer()}
			<button type="button" class="btn" onclick={() => (resetOpen = false)}
				>{t('games.settings.cancel')}</button
			>
			<button
				type="submit"
				class="btn danger"
				disabled={resetWord.trim().toUpperCase() !== t('games.settings.confirm_word') || busy}
				>{t('games.settings.reset_confirm')}</button
			>
		{/snippet}
	</Modal>
{/if}

{#if achResetOpen}
	<Modal
		title={t('games.admin.ach.reset')}
		size="sm"
		onclose={() => (achResetOpen = false)}
		{busy}
		onsubmit={doAchReset}
	>
		<p class="text-sm font-medium">{accountName}</p>
		<p class="mt-2 text-sm text-neutral-300">
			{t('games.admin.ach.reset_hint', { word: t('games.settings.confirm_word') })}
		</p>
		<input
			class="inp mt-2 w-full"
			bind:value={achResetWord}
			autocomplete="off"
			aria-label={t('games.settings.reset_word')}
			data-testid="ach-reset-word"
		/>
		{#snippet footer()}
			<button type="button" class="btn" onclick={() => (achResetOpen = false)}
				>{t('games.settings.cancel')}</button
			>
			<button
				type="submit"
				class="btn danger"
				disabled={achResetWord.trim().toUpperCase() !== t('games.settings.confirm_word') || busy}
				data-testid="ach-reset-confirm">{t('games.settings.reset_confirm')}</button
			>
		{/snippet}
	</Modal>
{/if}

<style>
	.sel {
		border-color: var(--color-gold, #bda24d);
	}
	.off {
		opacity: 0.55;
	}
	.panel {
		margin-top: 1.5rem;
		border-radius: 1rem;
		border: 1px solid rgba(255, 255, 255, 0.1);
		background: rgba(255, 255, 255, 0.02);
		padding: 1.25rem;
	}
	.panel h2 {
		margin-bottom: 0.9rem;
		font-size: 1.15rem;
		font-weight: 600;
	}
	.check {
		display: inline-flex;
		align-items: center;
		gap: 0.5rem;
		font-size: 0.9rem;
	}
	.hint {
		margin-top: 0.5rem;
		font-size: 0.8rem;
		color: #a3a3a3;
	}
	.inp {
		border-radius: 0.5rem;
		border: 1px solid rgba(255, 255, 255, 0.15);
		background: #000;
		padding: 0.3rem 0.55rem;
		font-size: 0.9rem;
	}
	.tbl {
		width: 100%;
		border-collapse: collapse;
		font-size: 0.875rem;
	}
	.tbl th {
		text-align: left;
		font-weight: 500;
		color: #a3a3a3;
		padding: 0.4rem 0.6rem;
		border-bottom: 1px solid rgba(255, 255, 255, 0.1);
		white-space: nowrap;
	}
	.tbl td {
		padding: 0.4rem 0.6rem;
		border-bottom: 1px solid rgba(255, 255, 255, 0.05);
	}
	.btn,
	.btn-gold {
		display: inline-flex;
		align-items: center;
		gap: 0.35rem;
		border-radius: 9999px;
		padding: 0.35rem 0.9rem;
		font-size: 0.85rem;
	}
	.btn {
		background: rgba(255, 255, 255, 0.06);
		border: 1px solid rgba(255, 255, 255, 0.12);
	}
	.btn-gold {
		background: var(--color-gold, #bda24d);
		color: #000;
		font-weight: 600;
	}
	.btn:disabled,
	.btn-gold:disabled {
		opacity: 0.45;
	}
	.danger {
		border-color: rgba(255, 90, 90, 0.4);
		color: #fca5a5;
	}
</style>
