<!--
  Faza 38 — "Ustawienia gier": sound (master, music, effects), effects and
  reduced motion, colour-blind colours, default levels, the fox's skin and
  the board's theme, keys, privacy (hide from leaderboards), Lisie Oko's
  libraries, exporting and resetting one's own scores.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { buildAuthHeader } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import { gameSettings } from '$lib/games/engine/settings.svelte';
	import { fetchMeta, resetMine, call, type MetaResponse } from '$lib/games/engine/api';
	import { ACTIONS, DEFAULT_KEYS, keymap, type Action } from '$lib/games/engine/input';
	import { cosmeticName, levelLabel } from '$lib/games/ui/labels';
	import { device, type DeviceChoice } from '$lib/games/engine/device.svelte';
	import type { components } from '$lib/api/schema';

	type Pool = components['schemas']['PoolResponse'];
	let token = '';
	let meta = $state<MetaResponse | null>(null);
	let pool = $state<Pool | null>(null);
	let capturing = $state<Action | null>(null);
	let resetOpen = $state(false);
	let resetGame = $state<string>('');
	let resetWord = $state('');
	let resetBusy = $state(false);

	const s = $derived(gameSettings.value);
	const keys = $derived(keymap(s.keys));
	const GAMES = ['flappy-fox', 'dlugi-lis', 'lisie-oko'];
	const LEVELS: Record<string, string[]> = {
		'flappy-fox': ['easy', 'normal', 'hard', 'nightmare'],
		'dlugi-lis': ['easy', 'normal', 'hard', 'nightmare'],
		'lisie-oko': ['easy', 'medium', 'hard', 'very_hard']
	};

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		device.load();
		void gameSettings.load(token);
		fetchMeta(token)
			.then((m) => (meta = m))
			.catch(() => undefined);
		call<Pool>(token, '/api/games/lisie-oko/pool')
			.then((p) => (pool = p))
			.catch(() => undefined);
		return () => void gameSettings.flush();
	});

	const allowed = (key: string, kind: string) => {
		const c = meta?.cosmetics.find((x) => x.key === key && x.kind === kind);
		return !!c && (!c.unlocked_by || gameSettings.unlocked.includes(c.unlocked_by));
	};

	function setLevel(game: string, level: string) {
		gameSettings.update({ difficulty: { ...s.difficulty, [game]: level } });
	}

	function toggleLibrary(id: string) {
		const list = s.eye_excluded_libraries.includes(id)
			? s.eye_excluded_libraries.filter((x) => x !== id)
			: [...s.eye_excluded_libraries, id];
		gameSettings.update({ eye_excluded_libraries: list });
	}

	function capture(e: KeyboardEvent) {
		if (!capturing) return;
		e.preventDefault();
		e.stopPropagation();
		if (e.code !== 'Escape' || capturing === 'pause') {
			gameSettings.update({ keys: { ...s.keys, [capturing]: [e.code] } });
		}
		capturing = null;
	}

	function resetKeys() {
		gameSettings.update({ keys: {} });
	}

	async function exportScores() {
		try {
			const r = await fetch('/api/games/me/export', { headers: buildAuthHeader(token) });
			if (!r.ok) throw new Error();
			const blob = await r.blob();
			const a = document.createElement('a');
			a.href = URL.createObjectURL(blob);
			a.download = 'lisek-games-scores.json';
			a.click();
			setTimeout(() => URL.revokeObjectURL(a.href), 2000);
		} catch {
			showToast('error', t('games.settings.export_failed'));
		}
	}

	async function doReset(e: SubmitEvent) {
		e.preventDefault();
		resetBusy = true;
		try {
			const r = await resetMine(token, resetGame || null, resetWord);
			showToast('success', t('games.settings.reset_done', { count: r.removed }));
			resetOpen = false;
			resetWord = '';
		} catch {
			showToast('error', t('games.settings.reset_failed'));
		} finally {
			resetBusy = false;
		}
	}
</script>

<svelte:window onkeydown={capture} />
<svelte:head><title>{t('games.settings.title')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 pt-24 pb-16 text-white">
	<div class="mx-auto max-w-3xl">
		<a
			href={resolve('/games')}
			class="mb-4 inline-flex items-center gap-1.5 text-sm text-neutral-400 hover:text-white"
			><Icon name="back" class="size-4" />{t('games.back')}</a
		>
		<h1 class="flex items-center gap-3 text-3xl font-bold">
			<Icon name="settings" class="size-7 text-gold" />{t('games.settings.title')}
		</h1>
		{#if gameSettings.offline}<p class="mt-2 text-sm text-amber-300" role="status">
				{t('games.settings.offline')}
			</p>{/if}

		<section class="panel" aria-labelledby="sound">
			<h2 id="sound">{t('games.settings.sound')}</h2>
			{#each [['master', s.master], ['music', s.music], ['sfx', s.sfx]] as const as [key, value] (key)}
				<label class="row">
					<span>{t(`games.settings.${key}`)}</span>
					<input
						type="range"
						min="0"
						max="1"
						step="0.05"
						{value}
						oninput={(e) => gameSettings.update({ [key]: Number(e.currentTarget.value) })}
						class="accent-gold"
					/>
					<span class="w-10 text-right text-sm text-neutral-400 tabular-nums"
						>{Math.round(value * 100)}</span
					>
				</label>
			{/each}
			<label class="check"
				><input
					type="checkbox"
					checked={s.muted}
					onchange={(e) => gameSettings.update({ muted: e.currentTarget.checked })}
				/><span>{t('games.settings.muted')}</span></label
			>
			<p class="hint">{t('games.settings.music_note')}</p>
		</section>

		<section class="panel" aria-labelledby="look">
			<h2 id="look">{t('games.settings.look')}</h2>
			<label class="check"
				><input
					type="checkbox"
					checked={s.reduced_motion}
					onchange={(e) => gameSettings.update({ reduced_motion: e.currentTarget.checked })}
				/><span>{t('games.settings.reduced_motion')}</span></label
			>
			<label class="check"
				><input
					type="checkbox"
					checked={s.colorblind}
					onchange={(e) => gameSettings.update({ colorblind: e.currentTarget.checked })}
				/><span>{t('games.settings.colorblind')}</span></label
			>
			{#each ['skin', 'theme'] as kind (kind)}
				<p class="mt-4 mb-2 text-sm text-neutral-300">{t(`games.settings.${kind}`)}</p>
				<div class="flex flex-wrap gap-2">
					{#each (meta?.cosmetics ?? []).filter((c) => c.kind === kind) as c (c.key)}
						{@const ok = allowed(c.key, kind)}
						{@const on = (kind === 'skin' ? s.skin : s.theme) === c.key}
						<button
							type="button"
							class="chip {on ? 'on' : ''}"
							disabled={!ok}
							aria-pressed={on}
							title={ok ? '' : t('games.settings.locked')}
							onclick={() =>
								gameSettings.update(kind === 'skin' ? { skin: c.key } : { theme: c.key })}
						>
							{#if !ok}<GameIcon name="lock" class="size-3.5" />{/if}{cosmeticName(c.key)}
						</button>
					{/each}
				</div>
			{/each}
		</section>

		<section class="panel" aria-labelledby="device">
			<h2 id="device">{t('games.settings.device')}</h2>
			<label class="row">
				<span>{t('games.settings.tv_mode')}</span>
				<select
					class="sel"
					value={device.tv}
					onchange={(e) => device.set({ tv: e.currentTarget.value as DeviceChoice })}
					data-testid="tv-mode"
				>
					{#each ['auto', 'on', 'off'] as o (o)}<option value={o}
							>{t(`games.settings.choice.${o}`)}</option
						>{/each}
				</select>
			</label>
			<label class="row">
				<span>{t('games.settings.low_quality')}</span>
				<select
					class="sel"
					value={device.quality}
					onchange={(e) => device.set({ quality: e.currentTarget.value as DeviceChoice })}
					data-testid="low-quality"
				>
					{#each ['auto', 'on', 'off'] as o (o)}<option value={o}
							>{t(`games.settings.choice.${o}`)}</option
						>{/each}
				</select>
			</label>
			<p class="hint">{t('games.settings.device_hint')}</p>
		</section>

		<section class="panel" aria-labelledby="levels">
			<h2 id="levels">{t('games.settings.levels')}</h2>
			{#each GAMES as g (g)}
				<div class="row">
					<span>{t(`games.names.${g.replace('-', '_')}`)}</span>
					<select
						class="sel"
						value={s.difficulty[g] ?? ''}
						onchange={(e) => setLevel(g, e.currentTarget.value)}
					>
						{#each LEVELS[g] as l (l)}<option value={l}>{levelLabel(g, l)}</option>{/each}
					</select>
				</div>
			{/each}
		</section>

		<section class="panel" aria-labelledby="keys">
			<h2 id="keys">{t('games.settings.keys')}</h2>
			<ul class="flex flex-col gap-1.5">
				{#each ACTIONS as a (a)}
					<li class="row">
						<span>{t(`games.settings.actions.${a}`)}</span>
						<code class="rounded bg-white/5 px-2 py-0.5 text-xs">{keys[a].join(', ')}</code>
						<button
							type="button"
							class="chip"
							onclick={() => (capturing = a)}
							aria-pressed={capturing === a}
							>{capturing === a
								? t('games.settings.press_key')
								: t('games.settings.change')}</button
						>
					</li>
				{/each}
			</ul>
			<button
				type="button"
				class="link mt-2"
				onclick={resetKeys}
				disabled={JSON.stringify(keys) === JSON.stringify(DEFAULT_KEYS)}
				>{t('games.settings.default_keys')}</button
			>
		</section>

		<section class="panel" aria-labelledby="eye">
			<h2 id="eye">{t('games.names.lisie_oko')}</h2>
			<p class="hint">{t('games.settings.eye_libraries')}</p>
			{#if pool}
				<ul class="mt-2 flex flex-col gap-1.5">
					{#each pool.libraries as l (l.library_id)}
						<li>
							<label class="check">
								<input
									type="checkbox"
									disabled={l.excluded_by_admin}
									checked={!l.excluded_by_admin && !s.eye_excluded_libraries.includes(l.library_id)}
									onchange={() => toggleLibrary(l.library_id)}
								/>
								<span>{l.name}</span>
								<span class="text-xs text-neutral-400"
									>{l.excluded_by_admin
										? t('games.settings.excluded_by_admin')
										: t('games.eye.ready_short', { movies: l.movies, series: l.series })}</span
								>
							</label>
						</li>
					{/each}
				</ul>
			{/if}
		</section>

		<section class="panel" aria-labelledby="privacy">
			<h2 id="privacy">{t('games.settings.privacy')}</h2>
			<label class="check"
				><input
					type="checkbox"
					checked={s.hidden}
					onchange={(e) => gameSettings.update({ hidden: e.currentTarget.checked })}
				/><span>{t('games.settings.hidden')}</span></label
			>
			<div class="mt-4 flex flex-wrap gap-2">
				<button type="button" class="chip" onclick={exportScores}
					><Icon name="download" class="size-4" />{t('games.settings.export')}</button
				>
				<button type="button" class="chip danger" onclick={() => (resetOpen = true)}
					><Icon name="trash" class="size-4" />{t('games.settings.reset')}</button
				>
			</div>
		</section>
	</div>
</main>

{#if resetOpen}
	<Modal
		title={t('games.settings.reset')}
		size="sm"
		onclose={() => (resetOpen = false)}
		busy={resetBusy}
		onsubmit={doReset}
	>
		<label class="flex flex-col gap-1 text-sm">
			<span>{t('games.settings.reset_which')}</span>
			<select class="sel" bind:value={resetGame}>
				<option value="">{t('games.settings.reset_all')}</option>
				{#each GAMES as g (g)}<option value={g}>{t(`games.names.${g.replace('-', '_')}`)}</option
					>{/each}
			</select>
		</label>
		<p class="mt-3 text-sm text-neutral-300">
			{t('games.settings.reset_warning', { word: t('games.settings.confirm_word') })}
		</p>
		<input
			class="sel mt-2 w-full"
			bind:value={resetWord}
			autocomplete="off"
			aria-label={t('games.settings.reset_word')}
		/>
		{#snippet footer()}
			<button type="button" class="chip" onclick={() => (resetOpen = false)}
				>{t('games.settings.cancel')}</button
			>
			<button
				type="submit"
				class="chip danger"
				disabled={resetWord.trim().toUpperCase() !== t('games.settings.confirm_word') || resetBusy}
				>{t('games.settings.reset_confirm')}</button
			>
		{/snippet}
	</Modal>
{/if}

<style>
	.panel {
		margin-top: 1.5rem;
		border-radius: 1rem;
		border: 1px solid rgba(255, 255, 255, 0.1);
		background: rgba(255, 255, 255, 0.02);
		padding: 1.25rem;
	}
	.panel h2 {
		font-size: 1.1rem;
		font-weight: 600;
		margin-bottom: 0.75rem;
	}
	.row {
		display: flex;
		align-items: center;
		gap: 0.75rem;
		padding: 0.25rem 0;
	}
	.row > span:first-child {
		min-width: 8rem;
		flex: 1;
	}
	.row input[type='range'] {
		flex: 2;
	}
	.check {
		display: flex;
		align-items: center;
		gap: 0.6rem;
		padding: 0.3rem 0;
	}
	.hint {
		margin-top: 0.4rem;
		font-size: 0.8rem;
		color: #a3a3a3;
	}
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 0.35rem;
		border-radius: 9999px;
		padding: 0.35rem 0.85rem;
		font-size: 0.85rem;
		background: rgba(255, 255, 255, 0.06);
		border: 1px solid rgba(255, 255, 255, 0.1);
	}
	.chip.on {
		background: var(--color-gold, #bda24d);
		color: #000;
	}
	.chip:disabled {
		opacity: 0.5;
	}
	.chip.danger {
		border-color: rgba(255, 90, 90, 0.4);
		color: #fca5a5;
	}
	.sel {
		border-radius: 0.5rem;
		border: 1px solid rgba(255, 255, 255, 0.15);
		background: #000;
		padding: 0.35rem 0.6rem;
		font-size: 0.9rem;
	}
	.link {
		font-size: 0.85rem;
		color: #bda24d;
	}
	.link:disabled {
		opacity: 0.4;
	}
</style>
