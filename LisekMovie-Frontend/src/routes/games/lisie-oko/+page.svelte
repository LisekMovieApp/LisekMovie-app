<!--
  Faza 38 — Lisie Oko: guess the film or series from a frame of its
  trickplay. The whole game runs on the server: the page only gets a
  one-use address of the cropped frame, never the title or the item's id,
  until the round is over. Daily set (the same for everybody), training
  and a timed challenge.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import { imageUrl } from '$lib/media/api';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import Leaderboard from '$lib/games/ui/Leaderboard.svelte';
	import { GameAudio } from '$lib/games/engine/audio';
	import { gameSettings } from '$lib/games/engine/settings.svelte';
	import { isTyping } from '$lib/games/engine/input';
	import { announceAchievements } from '$lib/games/ui/announce';
	import { levelLabel } from '$lib/games/ui/labels';
	import { secondsLeft, shareText } from '$lib/games/eye/share';
	import {
		eyeAction,
		eyeGuess,
		eyePool,
		eyeSeasons,
		eyeStart,
		eyeSuggest,
		GameApiError,
		type EyePool,
		type EyeSeasons,
		type EyeSession,
		type EyeSuggestion
	} from '$lib/games/engine/api';

	const LEVELS = ['easy', 'medium', 'hard', 'very_hard'];
	const ROUNDS = [5, 10, 20, 0];

	let token = $state('');
	let pool = $state<EyePool | null>(null);
	let loadError = $state<string | null>(null);
	let session = $state<EyeSession | null>(null);
	let busy = $state(false);
	let level = $state('medium');
	let rounds = $state(10);
	let boardRefresh = $state(0);

	// The answer box.
	let query = $state('');
	let suggestions = $state<EyeSuggestion[]>([]);
	let highlighted = $state(-1);
	let picked = $state<EyeSuggestion | null>(null);
	let seasons = $state<EyeSeasons>([]);
	let season = $state<number | null>(null);
	let episode = $state<number | null>(null);
	let suggestTimer: ReturnType<typeof setTimeout> | null = null;
	let input = $state<HTMLInputElement>();
	let frameLoaded = $state(false);

	// Timed rounds.
	let roundStarted = $state(0);
	let now = $state(Date.now());
	let lastRound = '';

	let audio: GameAudio | null = null;

	const round = $derived(session?.round ?? null);
	const playing = $derived(!!session && !session.finished);
	const needSeason = $derived(
		!!picked && picked.kind === 'series' && round?.series_mode !== 'title'
	);
	const needEpisode = $derived(
		!!picked && picked.kind === 'series' && round?.series_mode === 'episode'
	);
	const episodes = $derived(seasons.find((s) => s.season === season)?.episodes ?? []);
	const canGuess = $derived(
		!!picked && (!needSeason || season !== null) && (!needEpisode || episode !== null) && !busy
	);
	const left = $derived(
		session?.time_limit && round && !round.done
			? secondsLeft(session.time_limit, roundStarted, now)
			: null
	);
	const today = new Date().toLocaleDateString('pl-PL');

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void gameSettings.load(token);
		void refreshPool();
		audio = new GameAudio();
		const tick = setInterval(() => (now = Date.now()), 250);
		return () => {
			clearInterval(tick);
			audio?.dispose();
			void gameSettings.flush();
		};
	});

	$effect(() => {
		const s = gameSettings.value;
		audio?.setVolumes({ master: s.master, music: s.music, sfx: s.sfx, muted: s.muted });
	});

	// A new round: clear the answer box, restart the clock.
	$effect(() => {
		const index = round?.index ?? -1;
		const key = session ? `${session.token}:${index}` : '';
		if (key !== lastRound) {
			lastRound = key;
			clearAnswer();
			frameLoaded = false;
			roundStarted = Date.now();
		}
	});

	// Out of time: the round counts as missed.
	$effect(() => {
		if (left === 0 && !busy && round && !round.done) void act('skip');
	});

	async function refreshPool() {
		try {
			pool = await eyePool(token);
			loadError = null;
		} catch (e) {
			loadError = e instanceof GameApiError && e.messagePl ? e.messagePl : t('games.load_failed');
		}
	}

	function failed(e: unknown) {
		const message =
			e instanceof GameApiError && e.messagePl ? e.messagePl : t('games.eye.action_failed');
		showToast('error', message);
	}

	async function start(mode: string) {
		audio?.unlock();
		busy = true;
		try {
			session = await eyeStart(
				token,
				mode,
				mode === 'daily' ? undefined : level,
				mode === 'training' ? rounds : undefined
			);
			audio?.play('start');
			audio?.music('eye');
		} catch (e) {
			failed(e);
			void refreshPool();
		} finally {
			busy = false;
		}
	}

	async function act(action: 'zoom' | 'skip' | 'next' | 'end') {
		if (!session || busy) return;
		busy = true;
		try {
			const before = session.round?.done;
			session = await eyeAction(token, session.token, action);
			if (action === 'zoom') audio?.play('zoom');
			if (action === 'skip' && !before) audio?.play('wrong');
			if (session.finished) over();
		} catch (e) {
			failed(e);
		} finally {
			busy = false;
		}
	}

	async function guess() {
		if (!session || !picked || !canGuess) return;
		busy = true;
		try {
			const result = await eyeGuess(token, session.token, {
				kind: picked.kind,
				id: picked.id,
				season: needSeason ? season : null,
				episode: needEpisode ? episode : null
			});
			const r = result.round;
			if (r?.done) audio?.play(r.correct ? 'correct' : 'wrong');
			else audio?.play('wrong');
			session = result;
			if (r && !r.done) clearAnswer();
			if (session.finished) over();
		} catch (e) {
			failed(e);
		} finally {
			busy = false;
		}
	}

	function over() {
		audio?.music(null);
		audio?.play('gameover');
		const s = session?.summary;
		if (s) announceAchievements(s.new_achievements);
		boardRefresh++;
		void refreshPool();
	}

	function clearAnswer() {
		query = '';
		suggestions = [];
		highlighted = -1;
		picked = null;
		seasons = [];
		season = null;
		episode = null;
	}

	function typed() {
		picked = null;
		if (suggestTimer) clearTimeout(suggestTimer);
		const q = query.trim();
		if (q.length < 2 || !session) {
			suggestions = [];
			return;
		}
		const at = session.token;
		suggestTimer = setTimeout(async () => {
			try {
				const list = await eyeSuggest(token, at, q);
				if (query.trim() === q) {
					suggestions = list;
					highlighted = list.length ? 0 : -1;
				}
			} catch {
				suggestions = [];
			}
		}, 200);
	}

	async function pick(s: EyeSuggestion) {
		picked = s;
		query = s.year ? `${s.title} (${s.year})` : s.title;
		suggestions = [];
		highlighted = -1;
		season = null;
		episode = null;
		seasons = [];
		if (s.kind === 'series' && session && round?.series_mode !== 'title') {
			try {
				seasons = await eyeSeasons(token, session.token, s.id);
			} catch {
				seasons = [];
			}
		}
	}

	function answerKey(e: KeyboardEvent) {
		if (e.key === 'ArrowDown' && suggestions.length) {
			e.preventDefault();
			highlighted = (highlighted + 1) % suggestions.length;
		} else if (e.key === 'ArrowUp' && suggestions.length) {
			e.preventDefault();
			highlighted = (highlighted - 1 + suggestions.length) % suggestions.length;
		} else if (e.key === 'Enter') {
			e.preventDefault();
			if (suggestions.length && highlighted >= 0) void pick(suggestions[highlighted]);
			else if (canGuess) void guess();
		} else if (e.key === 'Escape') {
			suggestions = [];
		}
	}

	function pageKey(e: KeyboardEvent) {
		if (!playing || isTyping(e.target)) return;
		if (e.key === 'z' || e.key === 'Z') void act('zoom');
		else if ((e.key === 'n' || e.key === 'N' || e.key === 'Enter') && round?.done) void act('next');
		else if (e.key === '/') {
			e.preventDefault();
			input?.focus();
		}
	}

	async function share() {
		if (!session) return;
		const text = shareText({
			mode: session.mode,
			date: today,
			correct: session.correct,
			total: session.results.length,
			score: session.score,
			results: session.results,
			label: t('games.names.lisie_oko'),
			points: t('games.eye.points_short')
		});
		try {
			await navigator.clipboard.writeText(text);
			showToast('success', t('games.eye.copied'));
		} catch {
			showToast('error', t('games.eye.copy_failed'));
		}
	}

	function detailsHref(a: NonNullable<NonNullable<EyeSession['round']>['answer']>) {
		return resolve('/media/[id]', { id: a.item_id });
	}
</script>

<svelte:window onkeydown={pageKey} />
<svelte:head><title>{t('games.names.lisie_oko')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 pt-24 pb-16 text-white">
	<div class="mx-auto max-w-[110rem]">
		<a
			href={resolve('/games')}
			class="mb-4 inline-flex items-center gap-1.5 text-sm text-neutral-400 hover:text-white"
			><Icon name="back" class="size-4" />{t('games.back')}</a
		>
		<header class="mb-6 flex items-center gap-3">
			<GameIcon name="eye" class="size-9 text-gold" />
			<div>
				<h1 class="text-3xl font-bold">{t('games.names.lisie_oko')}</h1>
				<p class="text-sm text-neutral-400">{t('games.eye.subtitle')}</p>
			</div>
		</header>

		<div class="grid gap-6 xl:grid-cols-[minmax(0,1fr)_22rem]">
			<section aria-live="polite">
				{#if !session}
					{#if loadError}
						<p
							class="rounded-xl border border-red-500/30 bg-red-500/10 p-4 text-sm text-red-200"
							role="alert"
						>
							{loadError}
						</p>
					{:else if !pool}
						<p class="text-neutral-400">{t('games.eye.loading')}</p>
					{:else}
						<p class="mb-4 text-sm text-neutral-300" data-testid="eye-pool">
							{t('games.eye.ready', { movies: pool.movies, series: pool.series })}
						</p>
						{#if pool.movies + pool.series === 0}
							<p
								class="rounded-xl border border-amber-400/30 bg-amber-400/10 p-4 text-sm text-amber-100"
							>
								{t('games.eye.empty')}
							</p>
						{:else}
							<div class="grid gap-4 md:grid-cols-3">
								<article class="card">
									<h2>
										<GameIcon name="calendar" class="size-5 text-gold" />{t(
											'games.modes.lisie_oko.daily'
										)}
									</h2>
									<p>{t('games.eye.daily_hint', { count: pool.daily_count })}</p>
									<button
										type="button"
										class="btn-gold"
										disabled={busy || pool.daily === 'finished'}
										onclick={() => start('daily')}
									>
										{pool.daily === 'finished'
											? t('games.eye.daily_done')
											: pool.daily === 'open'
												? t('games.eye.resume')
												: t('games.play')}
									</button>
								</article>
								<article class="card">
									<h2>
										<GameIcon name="target" class="size-5 text-gold" />{t(
											'games.modes.lisie_oko.training'
										)}
									</h2>
									<label class="field"
										><span>{t('games.difficulty')}</span>
										<select bind:value={level}
											>{#each LEVELS as l (l)}<option value={l}>{levelLabel('lisie-oko', l)}</option
												>{/each}</select
										>
									</label>
									<label class="field"
										><span>{t('games.eye.rounds')}</span>
										<select bind:value={rounds}
											>{#each ROUNDS as r (r)}<option value={r}
													>{r === 0 ? t('games.eye.endless') : r}</option
												>{/each}</select
										>
									</label>
									<button
										type="button"
										class="btn-gold"
										disabled={busy}
										onclick={() => start('training')}>{t('games.play')}</button
									>
								</article>
								<article class="card">
									<h2>
										<GameIcon name="clock" class="size-5 text-gold" />{t(
											'games.modes.lisie_oko.timed'
										)}
									</h2>
									<p>{t('games.eye.timed_hint', { seconds: pool.timed_seconds })}</p>
									<label class="field"
										><span>{t('games.difficulty')}</span>
										<select bind:value={level}
											>{#each LEVELS as l (l)}<option value={l}>{levelLabel('lisie-oko', l)}</option
												>{/each}</select
										>
									</label>
									<button
										type="button"
										class="btn-gold"
										disabled={busy}
										onclick={() => start('timed')}>{t('games.play')}</button
									>
								</article>
							</div>
							<p class="mt-4 text-xs text-neutral-400">
								{t('games.eye.rules', { attempts: pool.max_attempts })}
							</p>
						{/if}
					{/if}
				{:else if session.finished}
					<div class="card items-center text-center" data-testid="eye-summary">
						<GameIcon name="trophy" class="size-10 text-gold" />
						<h2 class="justify-center text-2xl">{t('games.over')}</h2>
						<p class="text-4xl font-bold text-gold tabular-nums">{session.score}</p>
						<p>
							{t('games.eye.correct_of', {
								correct: session.correct,
								total: session.results.length
							})}
						</p>
						<p class="font-mono tracking-widest" aria-label={t('games.eye.results')}>
							{#each session.results as r, i (i)}<span class={r ? 'text-gold' : 'text-neutral-500'}
									>{r ? 'X' : '-'}</span
								>{/each}
						</p>
						{#if session.summary?.record}<p class="text-gold">{t('games.new_record')}</p>{/if}
						{#if session.summary?.rank}<p class="text-sm text-neutral-300">
								{t('games.rank', { rank: session.summary.rank })}
							</p>{/if}
						<div class="flex flex-wrap justify-center gap-2">
							<button type="button" class="btn" onclick={share}
								><Icon name="stack" class="size-4" />{t('games.eye.share')}</button
							>
							<button type="button" class="btn-gold" onclick={() => (session = null)}
								>{t('games.again')}</button
							>
						</div>
					</div>
				{:else if round}
					<div class="mb-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm">
						<span>{t('games.eye.round', { n: round.index + 1, total: session.total ?? '∞' })}</span>
						<span>{levelLabel('lisie-oko', round.difficulty)}</span>
						<span class="text-gold tabular-nums"
							>{t('games.eye.score', { score: session.score })}</span
						>
						{#if session.combo > 1}<span class="text-gold"
								>{t('games.flappy.combo', { combo: session.combo })}</span
							>{/if}
						{#if left !== null}<span
								class="tabular-nums {left <= 5 ? 'text-red-300' : ''}"
								role="timer"><GameIcon name="clock" class="inline size-4" />{` ${left} s`}</span
							>{/if}
						<button
							type="button"
							class="ml-auto text-neutral-400 hover:text-white"
							onclick={() => act('end')}
							disabled={busy}>{t('games.eye.end')}</button
						>
					</div>

					<div class="eye-frame" class:revealed={round.done}>
						{#if !frameLoaded}<div class="absolute inset-0 animate-pulse bg-white/5"></div>{/if}
						<img
							src={round.frame_url}
							alt={t('games.eye.frame_alt')}
							onload={() => (frameLoaded = true)}
							draggable="false"
							data-testid="eye-frame"
						/>
						<span class="zoom-badge"
							>{t('games.eye.zoom', { step: round.zoom + 1, steps: round.zoom_steps })}</span
						>
					</div>
					{#if round.substituted}<p class="mt-2 text-xs text-neutral-400">
							{t('games.eye.substituted')}
						</p>{/if}

					{#if !round.done}
						<div class="mt-4 flex flex-wrap gap-2">
							<button
								type="button"
								class="btn"
								onclick={() => act('zoom')}
								disabled={busy || round.zoom + 1 >= round.zoom_steps}
								><GameIcon name="magnifier" class="size-4" />{t('games.eye.zoom_out')}</button
							>
							<button type="button" class="btn" onclick={() => act('skip')} disabled={busy}
								><Icon name="next" class="size-4" />{t('games.eye.skip')}</button
							>
							<span class="self-center text-sm text-neutral-400"
								>{t('games.eye.attempts', { count: round.attempts_left })}</span
							>
						</div>
						<form
							class="relative mt-4"
							onsubmit={(e) => {
								e.preventDefault();
								void guess();
							}}
						>
							<label for="eye-answer" class="mb-1 block text-sm text-neutral-300"
								>{t('games.eye.answer')}</label
							>
							<input
								id="eye-answer"
								bind:this={input}
								bind:value={query}
								oninput={typed}
								onkeydown={answerKey}
								autocomplete="off"
								role="combobox"
								aria-expanded={suggestions.length > 0}
								aria-controls="eye-suggestions"
								aria-activedescendant={highlighted >= 0 ? `eye-s-${highlighted}` : undefined}
								placeholder={t('games.eye.answer_placeholder')}
								class="w-full rounded-lg border border-white/15 bg-black px-3 py-2"
							/>
							{#if suggestions.length}
								<ul
									id="eye-suggestions"
									role="listbox"
									class="absolute z-20 mt-1 max-h-80 w-full overflow-auto rounded-lg border border-white/10 bg-neutral-900 shadow-xl"
								>
									{#each suggestions as s, i (s.kind + s.id)}
										<li id="eye-s-{i}" role="option" aria-selected={i === highlighted}>
											<button
												type="button"
												class="flex w-full items-center gap-3 px-3 py-2 text-left {i === highlighted
													? 'bg-white/10'
													: ''}"
												onmousedown={(e) => e.preventDefault()}
												onclick={() => pick(s)}
											>
												<img
													src={imageUrl(s.poster_url, token)}
													alt=""
													class="h-12 w-8 rounded object-cover"
													loading="lazy"
												/>
												<span class="flex-1"
													>{s.title}{#if s.year}<span class="text-neutral-400"
															>{` (${s.year})`}</span
														>{/if}</span
												>
												<span class="text-xs text-neutral-400"
													>{t(`games.eye.kinds.${s.kind}`)}</span
												>
											</button>
										</li>
									{/each}
								</ul>
							{/if}
							{#if needSeason}
								<div class="mt-3 flex flex-wrap gap-3">
									<label class="field"
										><span>{t('games.eye.season')}</span>
										<select bind:value={season} onchange={() => (episode = null)}>
											<option value={null}>{t('games.eye.choose')}</option>
											{#each seasons as s (s.season)}<option value={s.season}>{s.season}</option
												>{/each}
										</select>
									</label>
									{#if needEpisode}
										<label class="field"
											><span>{t('games.eye.episode')}</span>
											<select bind:value={episode} disabled={season === null}>
												<option value={null}>{t('games.eye.choose')}</option>
												{#each episodes as e (e)}<option value={e}>{e}</option>{/each}
											</select>
										</label>
									{/if}
								</div>
							{/if}
							{#if round.wrong.length}
								<p class="mt-2 text-sm text-red-300">
									{t('games.eye.wrong', { list: round.wrong.join(', ') })}
								</p>
							{/if}
							<button type="submit" class="btn-gold mt-3" disabled={!canGuess}
								>{t('games.eye.guess')}</button
							>
						</form>
					{:else if round.answer}
						{@const a = round.answer}
						<div
							class="mt-4 flex gap-4 rounded-xl border p-4 {round.correct
								? 'border-gold/50 bg-gold/10'
								: 'border-white/10 bg-white/5'}"
							data-testid="eye-reveal"
						>
							<img
								src={imageUrl(a.poster_url, token)}
								alt=""
								class="h-36 w-24 shrink-0 rounded-lg object-cover"
							/>
							<div class="flex min-w-0 flex-col gap-1">
								<p class="font-semibold {round.correct ? 'text-gold' : 'text-neutral-300'}">
									{round.correct
										? t('games.eye.right', { points: round.points })
										: t('games.eye.missed')}
								</p>
								<h3 class="text-xl font-bold">
									{a.title}{#if a.year}<span class="font-normal text-neutral-400"
											>{` (${a.year})`}</span
										>{/if}
								</h3>
								{#if a.season !== null && a.season !== undefined}
									<p class="text-sm text-neutral-300">
										{t('games.eye.season_episode', {
											season: a.season,
											episode: a.episode ?? '?'
										})}{#if a.episode_title}{` · ${a.episode_title}`}{/if}
									</p>
								{/if}
								{#if round.hit && a.kind === 'series' && round.hit.title}
									<p class="text-xs text-neutral-400">
										{t('games.eye.hit_parts', {
											season: round.hit.season ? t('games.eye.yes') : t('games.eye.no'),
											episode: round.hit.episode ? t('games.eye.yes') : t('games.eye.no')
										})}
									</p>
								{/if}
								{#if a.genres.length}<p class="text-xs text-neutral-400">
										{a.genres.join(', ')}
									</p>{/if}
								<div class="mt-auto flex flex-wrap gap-2 pt-2">
									<a href={detailsHref(a)} class="btn"
										><Icon name="external" class="size-4" />{t('games.eye.see')}</a
									>
									<button type="button" class="btn-gold" onclick={() => act('next')} disabled={busy}
										>{session.total !== null &&
										session.total !== undefined &&
										round.index + 1 >= session.total
											? t('games.eye.finish')
											: t('games.eye.next')}</button
									>
								</div>
							</div>
						</div>
					{/if}
				{/if}
			</section>

			<aside class="flex flex-col gap-4">
				{#if token}
					<Leaderboard
						{token}
						game="lisie-oko"
						difficulty="daily"
						mode="daily"
						refresh={boardRefresh}
						periods={['today', 'week', 'month', 'all']}
						initialPeriod="today"
					/>
				{/if}
				<p class="text-xs text-neutral-500">{t('games.eye.keys_hint')}</p>
			</aside>
		</div>
	</div>
</main>

<style>
	.card {
		display: flex;
		flex-direction: column;
		gap: 0.75rem;
		border-radius: 1rem;
		border: 1px solid rgba(255, 255, 255, 0.1);
		background: rgba(255, 255, 255, 0.03);
		padding: 1.25rem;
		font-size: 0.9rem;
		color: #d4d4d4;
	}
	.card h2 {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		font-size: 1.15rem;
		font-weight: 600;
		color: #fff;
	}
	.field {
		display: flex;
		flex-direction: column;
		gap: 0.25rem;
		font-size: 0.8rem;
		color: #a3a3a3;
	}
	.field select {
		border-radius: 0.5rem;
		border: 1px solid rgba(255, 255, 255, 0.15);
		background: #000;
		padding: 0.35rem 0.6rem;
		color: #fff;
		font-size: 0.9rem;
	}
	.btn,
	.btn-gold {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 0.4rem;
		border-radius: 9999px;
		padding: 0.5rem 1.1rem;
		font-size: 0.9rem;
		font-weight: 600;
	}
	.btn {
		background: rgba(255, 255, 255, 0.08);
		border: 1px solid rgba(255, 255, 255, 0.12);
	}
	.btn-gold {
		background: var(--color-gold, #bda24d);
		color: #000;
	}
	.btn:disabled,
	.btn-gold:disabled {
		opacity: 0.45;
	}
	/* The frame seen through the fox's eye: an almond shape with a gold rim. */
	.eye-frame {
		position: relative;
		aspect-ratio: 16 / 9;
		overflow: hidden;
		border-radius: 45% 45% 45% 45% / 30% 30% 30% 30%;
		border: 3px solid var(--color-gold, #bda24d);
		box-shadow:
			0 0 0 6px rgba(189, 162, 77, 0.15),
			0 20px 60px rgba(0, 0, 0, 0.6);
		background: #000;
		transition: border-radius 0.5s ease;
		max-height: 70vh;
	}
	.eye-frame.revealed {
		border-radius: 1rem;
	}
	.eye-frame img {
		width: 100%;
		height: 100%;
		object-fit: cover;
		user-select: none;
	}
	.zoom-badge {
		position: absolute;
		right: 1.5rem;
		bottom: 1rem;
		border-radius: 9999px;
		background: rgba(0, 0, 0, 0.7);
		padding: 0.2rem 0.6rem;
		font-size: 0.75rem;
	}
	@media (prefers-reduced-motion: reduce) {
		.eye-frame {
			transition: none;
		}
	}
</style>
