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
	import GameShell from '$lib/games/ui/GameShell.svelte';
	import { sharedAudio, type GameAudio } from '$lib/games/engine/audio';
	import { gameSettings } from '$lib/games/engine/settings.svelte';
	import { isTyping } from '$lib/games/engine/input';
	import { announceAchievements } from '$lib/games/ui/announce';
	import { errorText, formatDay, levelLabel, rememberAchievements } from '$lib/games/ui/labels';
	import { secondsLeft, shareText } from '$lib/games/eye/share';
	import {
		eyeAction,
		eyeGuess,
		eyePool,
		eyeSeasons,
		eyeStart,
		eyeSuggest,
		fetchMeta,
		type EyePool,
		type EyeSeasons,
		type EyeSession,
		type EyeSuggestion,
		type EyeChoice
	} from '$lib/games/engine/api';
	import { device } from '$lib/games/engine/device.svelte';
	import { holdBusy } from '$lib/app/staleClient';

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
	// Faza 47: no automatic reload for a new version during a round.
	$effect(() => (playing ? holdBusy('game') : undefined));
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
	const today = formatDay(new Date());

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void gameSettings.load(token);
		void refreshPool();
		// Achievement icons and tiers for the leaderboard's badges.
		fetchMeta(token)
			.then((m) => rememberAchievements(m.achievements))
			.catch(() => {});
		audio = sharedAudio();
		const tick = setInterval(() => (now = Date.now()), 250);
		return () => {
			clearInterval(tick);
			audio?.stop();
			void gameSettings.flush();
		};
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
			loadError = errorText(e, 'games.load_failed');
		}
	}

	function failed(e: unknown) {
		const message = errorText(e, 'games.eye.action_failed');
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

	async function act(action: 'zoom' | 'skip' | 'next' | 'end' | 'choices') {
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

	// Faza 39: the suggestion list floats over the page (fixed), below the
	// box or above it when the on-screen keyboard leaves no room below.
	let listStyle = $state('');
	function placeList() {
		if (!input || !suggestions.length) return;
		const r = input.getBoundingClientRect();
		const vv = window.visualViewport;
		const bottomEdge = vv ? vv.offsetTop + vv.height : window.innerHeight;
		const below = bottomEdge - r.bottom - 8;
		const above = r.top - 72;
		const up = below < 170 && above > below;
		const max = Math.max(110, Math.min(up ? above : below, 22 * 16));
		const edge = up ? `bottom:${window.innerHeight - r.top + 4}px` : `top:${r.bottom + 4}px`;
		listStyle = `left:${r.left}px;width:${r.width}px;${edge};max-height:${max}px`;
	}
	$effect(() => {
		void suggestions;
		placeList();
	});
	$effect(() => {
		const vv = window.visualViewport;
		if (!vv) return;
		vv.addEventListener('resize', placeList);
		vv.addEventListener('scroll', placeList);
		return () => {
			vv.removeEventListener('resize', placeList);
			vv.removeEventListener('scroll', placeList);
		};
	});
	// The highlighted suggestion stays in view inside the list (not the page).
	$effect(() => {
		if (highlighted < 0) return;
		document.getElementById(`eye-s-${highlighted}`)?.scrollIntoView({ block: 'nearest' });
	});

	// Faza 39: a TV remote picks from six titles instead of typing.
	let choicesButton = $state<HTMLButtonElement>();
	let choicesBox = $state<HTMLElement>();
	function pickChoice(c: EyeChoice) {
		const s = { ...c, library: '', poster_item: '' } as EyeSuggestion;
		if (c.kind === 'series' && round?.series_mode !== 'title') void pick(s);
		else {
			picked = s;
			void guess();
		}
	}
	// On a TV the focus waits on "Wybierz z listy", then on the first title.
	$effect(() => {
		if (!device.tvOn || !round || round.done) return;
		if (round.choices)
			choicesBox?.querySelector<HTMLElement>('button')?.focus({ preventScroll: true });
		else choicesButton?.focus({ preventScroll: true });
	});

	function detailsHref(a: NonNullable<NonNullable<EyeSession['round']>['answer']>) {
		return resolve('/media/[id]', { id: a.item_id });
	}
</script>

<svelte:window onkeydown={pageKey} onresize={placeList} />
<svelte:head><title>{t('games.names.lisie_oko')} · LisekMovie</title></svelte:head>

<GameShell label={t('games.names.lisie_oko')}>
	<!-- The top bar: back, the game's name, and in a game its round, score and clock. -->
	<header class="eye-top">
		<a href={resolve('/games')} class="back" aria-label={t('games.back')}
			><Icon name="back" class="size-5" /><span class="back-text">{t('games.back')}</span></a
		>
		<h1 class="eye-title" class:in-game={!!session}>
			<GameIcon name="eye" class="size-[1.4em] shrink-0 text-gold" /><span
				>{t('games.names.lisie_oko')}</span
			>
		</h1>
		{#if session && !session.finished && round}
			<div class="eye-stats" aria-live="polite">
				<span>{t('games.eye.round', { n: round.index + 1, total: session.total ?? '∞' })}</span>
				<span class="secondary">{levelLabel('lisie-oko', round.difficulty)}</span>
				<span class="text-gold tabular-nums">{t('games.eye.score', { score: session.score })}</span>
				{#if session.combo > 1}<span class="text-gold"
						>{t('games.flappy.combo', { combo: session.combo })}</span
					>{/if}
				{#if left !== null}<span
						class="inline-flex items-center gap-1 tabular-nums {left <= 5 ? 'text-red-300' : ''}"
						role="timer"><GameIcon name="clock" class="size-4" />{`${left} s`}</span
					>{/if}
			</div>
			<button
				type="button"
				class="end"
				onclick={() => act('end')}
				disabled={busy}
				data-testid="eye-end">{t('games.eye.end')}</button
			>
		{:else}
			<p class="eye-subtitle">{t('games.eye.subtitle')}</p>
		{/if}
	</header>

	{#if !session}
		<!-- Menu: what can be played; scrolls inside itself if it must. -->
		<div class="eye-menu">
			<section class="menu-main" aria-live="polite">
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
					<p class="mb-3 text-sm text-neutral-300" data-testid="eye-pool">
						{t('games.eye.ready', { movies: pool.movies, series: pool.series })}
					</p>
					{#if pool.movies + pool.series === 0}
						<p
							class="rounded-xl border border-amber-400/30 bg-amber-400/10 p-4 text-sm text-amber-100"
						>
							{t('games.eye.empty')}
						</p>
					{:else}
						<div class="mode-grid">
							<article class="card">
								<h2>
									<GameIcon name="calendar" class="size-5 text-gold" />{t(
										'games.modes.lisie_oko.daily'
									)}
								</h2>
								<p>{t('games.eye.daily_hint', { count: pool.daily_count })}</p>
								<button
									type="button"
									class="btn-gold mt-auto"
									disabled={busy || pool.daily === 'finished'}
									onclick={() => start('daily')}
									data-nav-default
									data-testid="start-daily"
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
								<div class="flex flex-wrap gap-3">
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
								</div>
								<button
									type="button"
									class="btn-gold mt-auto"
									disabled={busy}
									onclick={() => start('training')}
									data-testid="start-training">{t('games.play')}</button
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
									class="btn-gold mt-auto"
									disabled={busy}
									onclick={() => start('timed')}
									data-testid="start-timed">{t('games.play')}</button
								>
							</article>
						</div>
						<p class="mt-3 text-xs text-neutral-400">
							{t('games.eye.rules', { attempts: pool.max_attempts })}
						</p>
					{/if}
				{/if}
			</section>
			<aside class="menu-board">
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
			</aside>
		</div>
	{:else if session.finished}
		<!-- The game's summary, centred; a long one scrolls inside the card. -->
		<div class="eye-center">
			<div class="card summary" data-testid="eye-summary">
				<GameIcon name="trophy" class="mx-auto size-10 text-gold" />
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
					<button
						type="button"
						class="btn-gold"
						onclick={() => (session = null)}
						data-nav-default
						data-testid="eye-again">{t('games.again')}</button
					>
				</div>
			</div>
		</div>
	{:else if round}
		<!-- A round: the frame takes what space there is, the panel the rest. -->
		<div class="eye-play">
			<div class="eye-stage">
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
			</div>

			<div class="eye-panel">
				{#if round.substituted}<p class="secondary text-xs text-neutral-400">
						{t('games.eye.substituted')}
					</p>{/if}
				{#if !round.done}
					{#if round.choices}
						<div
							class="choices"
							role="group"
							aria-label={t('games.eye.choices_title')}
							bind:this={choicesBox}
						>
							{#each round.choices as c (c.kind + c.id)}
								<button
									type="button"
									class="choice"
									onclick={() => pickChoice(c)}
									disabled={busy}
									data-testid="eye-choice"
								>
									<img src={imageUrl(c.poster_url, token)} alt="" loading="lazy" />
									<span class="min-w-0 truncate"
										>{c.title}{#if c.year}<span class="text-neutral-400">{` (${c.year})`}</span
											>{/if}</span
									>
								</button>
							{/each}
						</div>
					{/if}
					<form
						class="answer"
						onsubmit={(e) => {
							e.preventDefault();
							void guess();
						}}
					>
						<label for="eye-answer" class="text-sm text-neutral-300">{t('games.eye.answer')}</label>
						<input
							id="eye-answer"
							bind:this={input}
							bind:value={query}
							oninput={typed}
							onkeydown={answerKey}
							onfocus={() => setTimeout(() => input?.scrollIntoView({ block: 'nearest' }), 300)}
							autocomplete="off"
							role="combobox"
							aria-expanded={suggestions.length > 0}
							aria-controls="eye-suggestions"
							aria-autocomplete="list"
							aria-activedescendant={highlighted >= 0 ? `eye-s-${highlighted}` : undefined}
							placeholder={t('games.eye.answer_placeholder')}
							class="answer-input"
							data-testid="eye-answer"
						/>
						{#if suggestions.length}
							<ul id="eye-suggestions" role="listbox" class="suggestions" style={listStyle}>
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
												class="h-12 w-8 shrink-0 rounded object-cover"
												loading="lazy"
											/>
											<span class="min-w-0 flex-1 truncate"
												>{s.title}{#if s.year}<span class="text-neutral-400">{` (${s.year})`}</span
													>{/if}</span
											>
											<span class="text-xs text-neutral-400">{t(`games.eye.kinds.${s.kind}`)}</span>
										</button>
									</li>
								{/each}
							</ul>
						{/if}
						{#if needSeason}
							<div class="flex flex-wrap gap-3">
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
							<p class="text-sm text-red-300">
								{t('games.eye.wrong', { list: round.wrong.join(', ') })}
							</p>
						{/if}
						<button type="submit" class="btn-gold" disabled={!canGuess} data-testid="eye-guess"
							>{t('games.eye.guess')}</button
						>
					</form>
					<div class="actions">
						<button
							type="button"
							class="btn"
							onclick={() => act('zoom')}
							disabled={busy || round.zoom + 1 >= round.zoom_steps}
							data-testid="eye-zoom"
							><GameIcon name="magnifier" class="size-4" />{t('games.eye.zoom_out')}</button
						>
						{#if !round.choices}
							<button
								type="button"
								class="btn"
								onclick={() => act('choices')}
								disabled={busy}
								bind:this={choicesButton}
								title={t('games.eye.choices_hint')}
								data-testid="eye-choices"
								><Icon name="queue" class="size-4" />{t('games.eye.choices')}</button
							>
						{/if}
						<button
							type="button"
							class="btn"
							onclick={() => act('skip')}
							disabled={busy}
							data-testid="eye-skip"
							><Icon name="next" class="size-4" />{t('games.eye.skip')}</button
						>
						<span class="text-sm text-neutral-400"
							>{t('games.eye.attempts', { count: round.attempts_left })}</span
						>
					</div>
				{:else if round.answer}
					{@const a = round.answer}
					<div
						class="reveal {round.correct ? 'right' : ''}"
						data-testid="eye-reveal"
						aria-live="polite"
					>
						<img src={imageUrl(a.poster_url, token)} alt="" class="poster" />
						<div class="flex min-w-0 flex-col gap-1">
							<p class="font-semibold {round.correct ? 'text-gold' : 'text-neutral-300'}">
								{round.correct
									? t('games.eye.right', { points: round.points })
									: round.timed_out
										? t('games.eye.timed_out')
										: t('games.eye.missed')}
							</p>
							<h3 class="reveal-title">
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
							{#if a.genres.length}<p class="secondary text-xs text-neutral-400">
									{a.genres.join(', ')}
								</p>{/if}
						</div>
					</div>
					<div class="actions">
						<button
							type="button"
							class="btn-gold"
							onclick={() => act('next')}
							disabled={busy}
							data-nav-default
							data-testid="eye-next"
							>{session.total !== null &&
							session.total !== undefined &&
							round.index + 1 >= session.total
								? t('games.eye.finish')
								: t('games.eye.next')}</button
						>
						<a href={detailsHref(a)} class="btn"
							><Icon name="external" class="size-4" />{t('games.eye.see')}</a
						>
					</div>
				{/if}
				<p class="secondary mt-auto text-xs text-neutral-500">{t('games.eye.keys_hint')}</p>
			</div>
		</div>
	{/if}
</GameShell>

<style>
	/* ---- top bar ---- */
	.eye-top {
		display: flex;
		align-items: center;
		gap: clamp(0.5rem, 1.5vw, 1.5rem);
		flex-wrap: wrap;
		min-height: 2.5rem;
	}
	.back {
		display: inline-flex;
		align-items: center;
		gap: 0.35rem;
		color: #a3a3a3;
		font-size: 0.9rem;
	}
	.back:hover {
		color: #fff;
	}
	.eye-title {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		font-size: clamp(1.15rem, 1rem + 1vw, 2rem);
		font-weight: 700;
	}
	.eye-title.in-game {
		font-size: clamp(1rem, 0.9rem + 0.5vw, 1.35rem);
	}
	.eye-subtitle {
		color: #a3a3a3;
		font-size: 0.9rem;
	}
	.eye-stats {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.25rem clamp(0.6rem, 1.2vw, 1.25rem);
		font-size: clamp(0.85rem, 0.75rem + 0.35vw, 1.1rem);
	}
	.end {
		margin-left: auto;
		color: #a3a3a3;
		font-size: 0.9rem;
	}
	.end:hover {
		color: #fff;
	}

	/* ---- menu ---- */
	.eye-menu {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
		display: grid;
		gap: var(--gap);
		grid-template-columns: minmax(0, 1fr);
		align-content: start;
	}
	@media (min-width: 1100px) {
		.eye-menu {
			grid-template-columns: minmax(0, 1fr) clamp(18rem, 24vw, 24rem);
		}
	}
	.mode-grid {
		display: grid;
		gap: var(--gap);
		grid-template-columns: repeat(auto-fit, minmax(15rem, 1fr));
	}

	/* ---- round ---- */
	.eye-play {
		flex: 1;
		min-height: 0;
		display: grid;
		gap: var(--gap);
		grid-template-columns: minmax(0, 1fr) clamp(17rem, 28vw, 30rem);
		grid-template-rows: minmax(0, 1fr);
	}
	/* Portrait (phones, tablets upright, narrow windows): frame on top. */
	@media (orientation: portrait), (max-width: 640px) {
		.eye-play {
			grid-template-columns: minmax(0, 1fr);
			grid-template-rows: minmax(0, 42%) minmax(0, 1fr);
		}
	}
	@media (orientation: portrait) and (max-width: 600px) {
		.eye-play {
			grid-template-rows: minmax(0, 36%) minmax(0, 1fr);
		}
	}
	.eye-stage {
		container-type: size;
		min-height: 0;
		min-width: 0;
		display: flex;
		align-items: center;
		justify-content: center;
	}
	/* The frame seen through the fox's eye, as large as its box allows (16:9). */
	.eye-frame {
		position: relative;
		width: min(100cqw - 12px, (100cqh - 12px) * 16 / 9);
		aspect-ratio: 16 / 9;
		overflow: hidden;
		border-radius: 45% / 30%;
		border: 3px solid var(--color-gold, #bda24d);
		box-shadow:
			0 0 0 6px rgba(189, 162, 77, 0.15),
			0 20px 60px rgba(0, 0, 0, 0.6);
		background: #000;
		transition: border-radius 0.5s ease;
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
	/* Bottom centre: the one place the eye-shaped mask never cuts. */
	.zoom-badge {
		position: absolute;
		left: 50%;
		bottom: 5%;
		transform: translateX(-50%);
		white-space: nowrap;
		border-radius: 9999px;
		background: rgba(0, 0, 0, 0.7);
		padding: 0.2rem 0.6rem;
		font-size: 0.75rem;
	}
	.eye-panel {
		min-height: 0;
		display: flex;
		flex-direction: column;
		gap: clamp(0.5rem, 1.4vh, 1rem);
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 2px;
	}
	.answer {
		display: flex;
		flex-direction: column;
		gap: clamp(0.4rem, 1vh, 0.75rem);
	}
	.answer-input {
		width: 100%;
		border-radius: 0.6rem;
		border: 1px solid rgba(255, 255, 255, 0.15);
		background: #000;
		padding: clamp(0.45rem, 1vh, 0.7rem) 0.8rem;
		font-size: clamp(1rem, 0.9rem + 0.3vw, 1.2rem);
	}
	.suggestions {
		position: fixed;
		z-index: 60;
		overflow-y: auto;
		overscroll-behavior: contain;
		border-radius: 0.6rem;
		border: 1px solid rgba(255, 255, 255, 0.12);
		background: #171717;
		box-shadow: 0 20px 40px rgba(0, 0, 0, 0.6);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.5rem;
	}
	.reveal {
		display: flex;
		gap: 1rem;
		border-radius: 0.9rem;
		border: 1px solid rgba(255, 255, 255, 0.1);
		background: rgba(255, 255, 255, 0.05);
		padding: clamp(0.6rem, 1.5vh, 1rem);
	}
	.reveal.right {
		border-color: rgba(189, 162, 77, 0.5);
		background: rgba(189, 162, 77, 0.1);
	}
	.poster {
		width: clamp(3.5rem, 7vw, 6rem);
		height: clamp(5.25rem, 10.5vw, 9rem);
		flex-shrink: 0;
		border-radius: 0.5rem;
		object-fit: cover;
		background: #1f1f1f;
	}
	.reveal-title {
		font-size: clamp(1.05rem, 0.9rem + 0.6vw, 1.5rem);
		font-weight: 700;
	}

	.choices {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 12rem), 1fr));
		gap: 0.4rem;
	}
	.choice {
		display: flex;
		align-items: center;
		gap: 0.6rem;
		border-radius: 0.6rem;
		border: 1px solid rgba(255, 255, 255, 0.12);
		background: rgba(255, 255, 255, 0.05);
		padding: 0.35rem 0.6rem;
		text-align: left;
		font-size: clamp(0.85rem, 0.8rem + 0.2vw, 1.05rem);
	}
	.choice img {
		width: 1.75rem;
		height: 2.6rem;
		flex-shrink: 0;
		border-radius: 0.3rem;
		object-fit: cover;
		background: #1f1f1f;
	}
	.choice:hover {
		border-color: rgba(189, 162, 77, 0.6);
	}
	.choice:focus-visible {
		outline: 3px solid var(--color-gold, #bda24d);
		outline-offset: 2px;
	}

	/* ---- summary ---- */
	.eye-center {
		flex: 1;
		min-height: 0;
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.summary {
		width: min(30rem, 100%);
		max-height: 100%;
		overflow-y: auto;
		align-items: center;
		text-align: center;
	}

	/* ---- shared ---- */
	.card {
		display: flex;
		flex-direction: column;
		gap: 0.75rem;
		border-radius: 1rem;
		border: 1px solid rgba(255, 255, 255, 0.1);
		background: rgba(255, 255, 255, 0.03);
		padding: clamp(0.9rem, 2vh, 1.25rem);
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
		padding: clamp(0.4rem, 1vh, 0.6rem) 1.1rem;
		font-size: clamp(0.85rem, 0.8rem + 0.2vw, 1rem);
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
	.btn:focus-visible,
	.btn-gold:focus-visible,
	.answer-input:focus-visible {
		outline: 3px solid var(--color-gold, #bda24d);
		outline-offset: 3px;
	}

	/* Low windows (phones on their side, small laptops): only what matters. */
	@media (max-height: 560px) {
		.secondary,
		.back-text,
		.eye-subtitle,
		.eye-title span {
			display: none;
		}
		.eye-top {
			min-height: 0;
		}
	}
	@media (max-width: 640px) {
		.back-text,
		.eye-title.in-game span {
			display: none;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.eye-frame {
			transition: none;
		}
	}
</style>
