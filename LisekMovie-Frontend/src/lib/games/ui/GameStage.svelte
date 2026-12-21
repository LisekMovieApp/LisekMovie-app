<!--
  Faza 38 — the shared frame of an arcade game (Flappy Fox, Długi Lis):
  the canvas with its loop, the title screen (level and mode), pause,
  game over with the summary, the toolbar (pause, sound, full screen),
  keys, touch and gamepad, the ticket from the server and the verified
  score, the leaderboard and achievements. The game itself is a `driver`.
-->
<script lang="ts" module>
	import type { Action } from '../engine/input';
	import type { RunResponse } from '../engine/api';
	import type { Sfx } from '../engine/audio';

	export interface GameDriver {
		/** A new game from the server's ticket (seed and parameters). */
		start(run: RunResponse): void;
		/** One step; `false` when the game is over. */
		step(): boolean;
		draw(
			ctx: CanvasRenderingContext2D,
			width: number,
			height: number,
			alpha: number,
			now: number,
			title: boolean
		): void;
		/** A key, button or gamepad action while playing. */
		action(a: Action): void;
		/** A tap or swipe direction (0 up … 3 left), or `null` for a tap. */
		touch(dir: number | null): void;
		result(): {
			score: number;
			ticks: number;
			inputs: { flaps?: number[]; turns?: [number, number][] };
		};
		score(): number;
		/** Długi Lis: the board size that fits the screen. */
		board?(width: number, height: number): [number, number];
		/** Music tempo (Długi Lis speeds up). */
		tempo?(): number;
		/** Set by the stage: plays an effect. */
		sound?: (name: Sfx, pitch?: number) => void;
	}
</script>

<script lang="ts">
	import { onMount, type Snippet } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { createCleanupStack } from '$lib/util/dispose';
	import Icon from '$lib/components/Icon.svelte';
	import { GameLoop } from '../engine/loop';
	import { sharedAudio, type GameAudio } from '../engine/audio';
	import { fitCanvas, watchSize } from '../engine/canvas';
	import {
		GamepadReader,
		actionsFor,
		codeOf,
		isTyping,
		keymap,
		swipeDirection
	} from '../engine/input';
	import { gameOwnsKey, guardGame, isBack, isMediaPause } from '../engine/guard';
	import { fetchMeta, finishRun, startRun, type FinishResponse } from '../engine/api';
	import { gameSettings } from '../engine/settings.svelte';
	import { device, FrameMeter } from '../engine/device.svelte';
	import GameIcon from '../GameIcon.svelte';
	import Leaderboard from './Leaderboard.svelte';
	import { errorText, levelLabel, modeLabel, rememberAchievements } from './labels';
	import { announceAchievements } from './announce';
	import { holdBusy } from '$lib/app/staleClient';

	let {
		game,
		title,
		subtitle,
		driver,
		music,
		difficulties,
		modes,
		hud,
		help
	}: {
		game: string;
		title: string;
		subtitle: string;
		driver: GameDriver;
		music: 'flappy' | 'snake';
		difficulties: string[];
		modes: string[];
		hud?: Snippet;
		help: string;
	} = $props();

	type Phase = 'title' | 'starting' | 'playing' | 'paused' | 'over';
	let phase = $state<Phase>('title');
	let difficulty = $state('normal');
	let mode = $state('classic');
	let score = $state(0);
	let result = $state<FinishResponse | null>(null);
	let saving = $state(false);
	let error = $state<string | null>(null);
	let refresh = $state(0);
	let fullscreen = $state(false);
	let musicBlocked = $state(false);
	let token = $state('');
	let runToken = '';
	let canvas = $state<HTMLCanvasElement>();
	let stage = $state<HTMLElement>();
	let audio: GameAudio | null = null;
	let loop: GameLoop | null = null;
	const pad = new GamepadReader();

	const s = $derived(gameSettings.value);

	// Faza 40: the engine follows the settings store itself (`sharedAudio`);
	// this component no longer copies volumes into it.

	function choose(kind: 'difficulty' | 'mode', value: string) {
		audio?.play('click');
		if (kind === 'difficulty') difficulty = value;
		else mode = value;
		gameSettings.update({
			[kind]: { ...(kind === 'difficulty' ? s.difficulty : s.mode), [game]: value }
		} as never);
	}

	async function start() {
		if (phase === 'starting' || phase === 'playing') return;
		audio?.unlock();
		audio?.play('start');
		phase = 'starting';
		error = null;
		result = null;
		try {
			const board =
				driver.board && canvas ? driver.board(canvas.clientWidth, canvas.clientHeight) : undefined;
			const run = await startRun(token, game, difficulty, mode, board);
			runToken = run.run_token;
			driver.start(run);
			score = 0;
			phase = 'playing';
			audio?.music(music);
			musicBlocked = audio?.blocked ?? false;
			loop?.play();
			canvas?.focus();
		} catch (e) {
			phase = 'title';
			error = errorText(e, 'games.start_failed');
		}
	}

	function pause() {
		if (phase !== 'playing') return;
		loop?.pause();
		audio?.suspend();
		phase = 'paused';
	}

	function resume() {
		if (phase !== 'paused') return;
		audio?.resume();
		phase = 'playing';
		loop?.play();
		canvas?.focus();
	}

	async function over() {
		phase = 'over';
		buzz(40);
		audio?.play('gameover');
		audio?.music(null);
		const r = driver.result();
		saving = true;
		try {
			result = await finishRun(token, runToken, r.score, r.ticks, r.inputs);
			refresh++;
			announceAchievements(result.new_achievements, audio);
			if (result.new_achievements.length) void gameSettings.load(token);
		} catch (e) {
			error = errorText(e, 'games.save_failed');
		} finally {
			saving = false;
		}
	}

	function toggleMute() {
		gameSettings.update({ muted: !s.muted });
	}

	async function toggleFullscreen() {
		try {
			if (document.fullscreenElement) await document.exitFullscreen();
			else await stage?.requestFullscreen();
		} catch {
			/* Not allowed here (e.g. iPhone Safari). */
		}
	}

	function onAction(a: Action) {
		if (a === 'mute') return toggleMute();
		if (a === 'fullscreen') return void toggleFullscreen();
		if (a === 'pause') return phase === 'paused' ? resume() : pause();
		if (phase === 'title' || phase === 'over') {
			if (a === 'flap') void start();
			return;
		}
		if (phase === 'paused') {
			if (a === 'flap') resume();
			return;
		}
		if (phase === 'playing') driver.action(a);
	}

	/** Keys, wheel and touch belong to the game while it is on (Faza 39). */
	const active = $derived(phase === 'playing' || phase === 'paused' || phase === 'starting');
	// Faza 47: a new version of the app never reloads the page mid-game.
	$effect(() => (active ? holdBusy('game') : undefined));

	function back() {
		if (phase === 'playing') pause();
		else if (phase === 'paused') {
			// Back twice: leave the game for the title screen (the ticket lapses).
			loop?.pause();
			audio?.music(null);
			phase = 'title';
		}
	}

	function onKey(e: KeyboardEvent) {
		if (isTyping(e.target) || e.altKey || e.ctrlKey || e.metaKey) return;
		const code = codeOf(e);
		const acts = actionsFor(code, keymap(s.keys));
		if (
			active &&
			gameOwnsKey({ code, key: e.key, keyCode: e.keyCode, target: e.target }, acts.length > 0)
		) {
			// Neither the page (scrolling) nor the spatial navigation sees it.
			e.preventDefault();
			e.stopPropagation();
		}
		if (isBack(e)) {
			if (!active) return;
			e.preventDefault();
			e.stopPropagation();
			return back();
		}
		if (e.repeat) return;
		if (isMediaPause(e)) {
			e.preventDefault();
			return phase === 'paused' ? resume() : pause();
		}
		if (!acts.length) return;
		if (!active) {
			// Menus: Enter or Space on a focused button is that button's own click.
			const onControl = (e.target as Element | null)?.closest?.('button, a, input, select, label');
			if (onControl && (code === 'Enter' || code === 'Space')) return;
			// Arrows stay the page's (spatial navigation); only OK / Space starts.
			const starts = code === 'Enter' || code === 'Space';
			const menuActs = acts.filter(
				(a) => (a === 'flap' && starts) || a === 'mute' || a === 'fullscreen'
			);
			if (!menuActs.length) return;
			e.preventDefault();
			for (const a of menuActs) onAction(a);
			return;
		}
		for (const a of acts) onAction(a);
	}

	// The focus follows the screen: the remote's OK always has a target.
	let playButton = $state<HTMLButtonElement>();
	let resumeButton = $state<HTMLButtonElement>();
	let againButton = $state<HTMLButtonElement>();
	$effect(() => {
		const target =
			phase === 'title'
				? playButton
				: phase === 'paused'
					? resumeButton
					: phase === 'over'
						? againButton
						: phase === 'playing'
							? canvas
							: null;
		if (target && document.activeElement !== target) target.focus({ preventScroll: true });
	});
	$effect(() => {
		document.documentElement.classList.toggle('game-on', active);
	});

	// Faza 39: the screen stays on while playing (Screen Wake Lock, where there is one).
	let wakeLock: { release(): Promise<void> } | null = null;
	async function keepAwake(on: boolean) {
		try {
			if (on && !wakeLock && 'wakeLock' in navigator) {
				wakeLock = await (
					navigator as Navigator & {
						wakeLock: { request(t: 'screen'): Promise<{ release(): Promise<void> }> };
					}
				).wakeLock.request('screen');
			} else if (!on && wakeLock) {
				const lock = wakeLock;
				wakeLock = null;
				await lock.release();
			}
		} catch {
			wakeLock = null;
		}
	}
	$effect(() => {
		void keepAwake(phase === 'playing');
	});

	/** A short buzz on phones (where the browser has it). */
	function buzz(ms: number) {
		if (device.tvOn || !window.matchMedia?.('(pointer: coarse)').matches) return;
		navigator.vibrate?.(ms);
	}
	const meter = new FrameMeter();
	const canFullscreen = typeof document !== 'undefined' && document.fullscreenEnabled !== false;

	let touchStart: { x: number; y: number } | null = null;
	function onPointerDown(e: PointerEvent) {
		audio?.unlock();
		touchStart = { x: e.clientX, y: e.clientY };
		if (phase === 'playing' && e.pointerType !== 'touch') driver.touch(null);
		else if (phase === 'playing' && music === 'flappy') driver.touch(null);
		else if (phase === 'title' || phase === 'over') void start();
		else if (phase === 'paused') resume();
	}
	function onPointerUp(e: PointerEvent) {
		if (!touchStart || phase !== 'playing' || music === 'flappy') return;
		const dir = swipeDirection(e.clientX - touchStart.x, e.clientY - touchStart.y, 18);
		if (dir !== null) driver.touch(dir);
		touchStart = null;
	}

	onMount(() => {
		const cleanup = createCleanupStack();
		token = getSessionCookieClientSide() ?? '';
		difficulty =
			gameSettings.value.difficulty[game] ??
			(difficulties.includes('normal') ? 'normal' : difficulties[0]);
		mode = gameSettings.value.mode[game] ?? modes[0];
		void gameSettings.load(token).then(() => {
			difficulty = gameSettings.value.difficulty[game] ?? difficulty;
			mode = gameSettings.value.mode[game] ?? mode;
		});
		void fetchMeta(token)
			.then((m) => rememberAchievements(m.achievements))
			.catch(() => undefined);
		audio = sharedAudio();
		driver.sound = (name, pitch) => audio?.play(name, pitch);
		cleanup.add('audio', () => audio?.stop());
		const ctx = canvas!.getContext('2d', { alpha: false })!;
		const resize = () => fitCanvas(canvas!);
		resize();
		cleanup.add('resize', watchSize(canvas!, resize));
		loop = new GameLoop({
			step: () => {
				const alive = driver.step();
				score = driver.score();
				if (audio && driver.tempo) audio.tempo = driver.tempo();
				if (!alive) queueMicrotask(() => void over());
				return alive;
			},
			render: (alpha, now) => {
				if (phase === 'playing') meter.frame(now, () => (device.slow = true));
				else meter.reset();
				pad.poll(onAction, (dir) => phase === 'playing' && driver.touch(dir));
				const dpr = canvas!.width / Math.max(1, canvas!.clientWidth);
				ctx.setTransform(1, 0, 0, 1, 0, 0);
				driver.draw(
					ctx,
					canvas!.clientWidth * dpr,
					canvas!.clientHeight * dpr,
					alpha,
					now,
					phase === 'title' || phase === 'starting'
				);
			},
			onHidden: () => {
				if (phase === 'playing') {
					audio?.suspend();
					phase = 'paused';
				}
			}
		});
		cleanup.add('loop', () => loop?.dispose());
		const fs = () => (fullscreen = !!document.fullscreenElement);
		document.addEventListener('fullscreenchange', fs);
		cleanup.add('fullscreen', () => document.removeEventListener('fullscreenchange', fs));
		cleanup.add('settings', () => void gameSettings.flush());
		cleanup.add('wake', () => void keepAwake(false));
		cleanup.add('guard', guardGame({ active: () => active, onKey, onBack: back }));
		return () => cleanup.run();
	});
</script>

<div class="stage-grid">
	<div
		bind:this={stage}
		class="game-stage relative h-full min-h-0 overflow-hidden rounded-2xl border border-gold/30 bg-black shadow-[0_20px_60px_rgba(0,0,0,0.5)] {fullscreen
			? 'rounded-none border-0'
			: ''}"
	>
		<canvas
			bind:this={canvas}
			tabindex="0"
			aria-label={t('games.canvas_label', { game: title })}
			class="block h-full w-full touch-none outline-none select-none {fullscreen ? 'h-dvh' : ''}"
			onpointerdown={onPointerDown}
			onpointerup={onPointerUp}
			data-testid="game-canvas"
			data-phase={phase}
			data-score={score}
		></canvas>

		<!-- HUD -->
		{#if phase === 'playing' || phase === 'paused'}
			<div
				class="pointer-events-none absolute inset-x-0 top-0 flex items-start justify-between p-3"
			>
				<div class="rounded-xl bg-black/45 px-3 py-1.5 backdrop-blur-sm" aria-live="off">
					<p class="text-3xl font-bold text-white tabular-nums drop-shadow" data-testid="score">
						{score}
					</p>
					{@render hud?.()}
				</div>
			</div>
		{/if}

		<!-- Toolbar -->
		<div class="absolute top-3 right-3 z-10 flex gap-1.5">
			{#if phase === 'playing'}
				<button type="button" class="tool" onclick={pause} aria-label={t('games.pause')}
					><Icon name="pause" class="size-5" /></button
				>
			{/if}
			<button
				type="button"
				class="tool"
				onclick={toggleMute}
				aria-label={s.muted ? t('games.unmute') : t('games.mute')}
				aria-pressed={s.muted}
				data-testid="mute"
			>
				<Icon name={s.muted ? 'muted' : 'volume'} class="size-5" />
			</button>
			{#if canFullscreen}
				<button
					type="button"
					class="tool"
					onclick={toggleFullscreen}
					aria-label={fullscreen ? t('games.exit_fullscreen') : t('games.fullscreen')}
				>
					<Icon name={fullscreen ? 'fullscreen_exit' : 'fullscreen'} class="size-5" />
				</button>
			{/if}
		</div>

		<!-- Title -->
		{#if phase === 'title' || phase === 'starting'}
			<div class="overlay" data-testid="title-screen">
				<div class="card">
					<h1 class="text-3xl font-bold tracking-tight text-white sm:text-4xl">{title}</h1>
					<p class="mt-1 text-sm text-neutral-300">{subtitle}</p>
					<fieldset class="mt-5">
						<legend class="mb-2 text-xs tracking-wider text-neutral-400 uppercase"
							>{t('games.difficulty')}</legend
						>
						<div class="flex flex-wrap justify-center gap-1.5">
							{#each difficulties as d (d)}
								<button
									type="button"
									class="chip {difficulty === d ? 'on' : ''}"
									aria-pressed={difficulty === d}
									onclick={() => choose('difficulty', d)}>{levelLabel(game, d)}</button
								>
							{/each}
						</div>
					</fieldset>
					<fieldset class="mt-4">
						<legend class="mb-2 text-xs tracking-wider text-neutral-400 uppercase"
							>{t('games.mode')}</legend
						>
						<div class="flex flex-wrap justify-center gap-1.5">
							{#each modes as m (m)}
								<button
									type="button"
									class="chip {mode === m ? 'on' : ''}"
									aria-pressed={mode === m}
									onclick={() => choose('mode', m)}>{modeLabel(game, m)}</button
								>
							{/each}
						</div>
					</fieldset>
					<button
						type="button"
						class="play mt-6"
						onclick={start}
						disabled={phase === 'starting'}
						bind:this={playButton}
						data-nav-default
						data-testid="play"
					>
						<Icon name="play" class="size-5" />{phase === 'starting'
							? t('games.starting')
							: t('games.play')}
					</button>
					<p class="help mt-3 text-xs text-neutral-400">{help}</p>
					{#if error}<p class="mt-3 text-sm text-red-300" role="alert">{error}</p>{/if}
				</div>
			</div>
		{/if}

		<!-- Pause -->
		{#if phase === 'paused'}
			<div class="overlay" data-testid="pause-screen">
				<div class="card">
					<GameIcon name="pause" class="mx-auto size-10 text-gold" />
					<h2 class="mt-2 text-2xl font-semibold">{t('games.paused')}</h2>
					<p class="mt-1 text-sm text-neutral-300">{t('games.paused_hint')}</p>
					<button
						type="button"
						class="play mt-5"
						onclick={resume}
						bind:this={resumeButton}
						data-testid="resume"><Icon name="play" class="size-5" />{t('games.resume')}</button
					>
				</div>
			</div>
		{/if}

		<!-- Game over -->
		{#if phase === 'over'}
			<div class="overlay" data-testid="over-screen">
				<div class="card">
					<p class="text-xs tracking-wider text-neutral-400 uppercase">{t('games.over')}</p>
					<p class="mt-1 text-6xl font-bold text-white tabular-nums" data-testid="final-score">
						{score}
					</p>
					<p class="mt-1 text-sm text-neutral-300">
						{levelLabel(game, difficulty)} · {modeLabel(game, mode)}
					</p>
					{#if saving}
						<p class="mt-3 text-sm text-neutral-400">{t('games.saving')}</p>
					{:else if result}
						{#if result.record && result.previous_best !== null && result.previous_best !== undefined}
							<p class="mt-3 flex items-center justify-center gap-1.5 font-semibold text-gold">
								<GameIcon name="crown" class="size-5" />{t('games.new_record')}
							</p>
						{:else if result.previous_best !== null && result.previous_best !== undefined}
							<p class="mt-3 text-sm text-neutral-300">
								{t('games.best', { best: result.previous_best })}
							</p>
						{:else}
							<p class="mt-3 text-sm text-neutral-300">{t('games.first_score')}</p>
						{/if}
						{#if result.rank}<p class="mt-1 text-sm text-neutral-300">
								{t('games.rank', { rank: result.rank })}
							</p>{/if}
						<p class="mt-1 text-xs text-neutral-500" data-testid="verified">
							{result.verified ? t('games.verified') : ''}
						</p>
					{/if}
					{#if error}<p class="mt-3 text-sm text-red-300" role="alert">{error}</p>{/if}
					<button
						type="button"
						class="play mt-5"
						onclick={start}
						bind:this={againButton}
						data-testid="again"><Icon name="replay" class="size-5" />{t('games.again')}</button
					>
					<button
						type="button"
						class="mt-2 block w-full text-sm text-neutral-400 hover:text-white"
						onclick={() => (phase = 'title')}>{t('games.change_level')}</button
					>
				</div>
			</div>
		{/if}
		{#if musicBlocked && phase === 'playing'}
			<p
				class="pointer-events-none absolute bottom-2 left-3 rounded bg-black/50 px-2 py-1 text-xs text-neutral-300"
			>
				{t('games.music_blocked')}
			</p>
		{/if}
	</div>

	<aside class="stage-board flex flex-col gap-4">
		<Leaderboard {token} {game} {difficulty} {mode} {refresh} />
	</aside>
</div>

<style>
	/* Faza 39: while a game is on the page does not bounce, refresh or zoom. */
	:global(html.game-on),
	:global(html.game-on body) {
		overscroll-behavior: none;
	}
	:global(html.game-on body) {
		touch-action: none;
	}
	/* Faza 39: the stage fills the game page's height (GameShell); the board
	   sits beside it, or under it in a box that scrolls on its own. */
	.stage-grid {
		flex: 1;
		min-height: 0;
		display: grid;
		gap: var(--gap, 1.5rem);
		grid-template-columns: minmax(0, 1fr) clamp(16rem, 20vw, 22rem);
		grid-template-rows: minmax(0, 1fr);
	}
	.stage-board {
		min-height: 0;
		overflow-y: auto;
	}
	@media (max-width: 1023px), (orientation: portrait) {
		.stage-grid {
			grid-template-columns: minmax(0, 1fr);
			grid-template-rows: 100% auto;
			overflow-y: auto;
			overscroll-behavior: contain;
		}
		.stage-board {
			overflow: visible;
		}
	}
	/* Low windows: a compact menu card, the essentials only. */
	@media (max-height: 560px) {
		/* Faza 40: wider, so long languages wrap less; if the card still has
		   to scroll, "Play" stays at its bottom edge, always in view. */
		.card {
			width: min(40rem, 100%);
			padding: 0.75rem 1rem 0;
		}
		.card .play {
			position: sticky;
			bottom: 0;
			box-shadow: 0 -0.75rem 0.75rem rgba(12, 12, 14, 0.9);
		}
		.card .play + .help,
		.card .play {
			margin-bottom: 0.75rem;
		}
		.card :global(h1) {
			font-size: 1.35rem;
		}
		.card fieldset {
			margin-top: 0.5rem;
		}
		.card legend,
		.card .help {
			display: none;
		}
		.chip {
			padding: 0.2rem 0.65rem;
			font-size: 0.8rem;
		}
		.play {
			margin-top: 0.6rem;
		}
	}
	.game-stage {
		overscroll-behavior: contain;
		touch-action: none;
	}
	.game-stage :global(button:focus-visible) {
		outline: 3px solid var(--color-gold, #bda24d);
		outline-offset: 3px;
	}
	.overlay {
		position: absolute;
		inset: 0;
		display: flex;
		align-items: center;
		justify-content: center;
		padding: 1rem;
		background: radial-gradient(ellipse at center, rgba(0, 0, 0, 0.35), rgba(0, 0, 0, 0.7));
		animation: fade 0.25s ease-out;
	}
	.card {
		width: min(26rem, 100%);
		border-radius: 1.25rem;
		border: 1px solid rgba(189, 162, 77, 0.35);
		background: rgba(12, 12, 14, 0.82);
		backdrop-filter: blur(8px);
		padding: 1.5rem;
		text-align: center;
		box-shadow: 0 20px 50px rgba(0, 0, 0, 0.5);
		max-height: 100%;
		overflow-y: auto;
	}
	.chip {
		border-radius: 9999px;
		padding: 0.35rem 0.85rem;
		font-size: 0.85rem;
		background: rgba(255, 255, 255, 0.06);
		color: #d4d4d4;
		border: 1px solid rgba(255, 255, 255, 0.08);
		transition: background 0.15s;
	}
	.chip:hover {
		background: rgba(255, 255, 255, 0.12);
	}
	.chip.on {
		background: var(--color-gold, #bda24d);
		color: #000;
		font-weight: 600;
	}
	.play {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 0.5rem;
		width: 100%;
		border-radius: 0.9rem;
		padding: 0.8rem 1rem;
		font-weight: 700;
		font-size: 1.05rem;
		background: var(--color-gold, #bda24d);
		color: #000;
		transition:
			transform 0.1s,
			filter 0.15s;
	}
	.play:hover {
		filter: brightness(1.08);
	}
	.play:active {
		transform: scale(0.98);
	}
	.play:disabled {
		opacity: 0.6;
	}
	.tool {
		display: flex;
		align-items: center;
		justify-content: center;
		width: 2.5rem;
		height: 2.5rem;
		border-radius: 9999px;
		background: rgba(0, 0, 0, 0.45);
		color: #fff;
		backdrop-filter: blur(4px);
	}
	.tool:hover {
		background: rgba(0, 0, 0, 0.7);
	}
	@keyframes fade {
		from {
			opacity: 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.overlay {
			animation: none;
		}
	}
</style>
