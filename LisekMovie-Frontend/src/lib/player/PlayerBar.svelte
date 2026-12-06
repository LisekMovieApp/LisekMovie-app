<!--
  Faza 28 — the audio bar along the bottom of every page while something
  plays: music (queue, shuffle, repeat, like, lyrics) or an audiobook
  (skips, speed, sleep timer, chapters). It lives in the root layout, so
  navigation never interrupts playback.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { clock, fetchLyrics, setLiked } from '$lib/music/api';
	import { currentLine, parseLrc, type LyricLine } from '$lib/music/queue';
	import { SPEEDS } from '$lib/audiobooks/api';
	import { itemCover, player } from './player.svelte';

	let panel = $state<'none' | 'queue' | 'lyrics'>('none');
	let token = $state('');
	let brokenCover = $state(false);
	let dragging = $state<number | null>(null);
	let lyrics = $state<{ key: string; lines: LyricLine[]; plain: string | null } | null>(null);
	let lyricsFailed = $state(false);

	$effect(() => {
		token = getSessionCookieClientSide() ?? '';
		void player.restore();
	});

	const item = $derived(player.current);
	const book = $derived(player.mode === 'book' ? player.book : null);
	const cover = $derived(itemCover(item, book, token));
	$effect(() => {
		void cover;
		brokenCover = false;
	});

	// The bar's height is kept free at the bottom of the page.
	$effect(() => {
		document.body.style.paddingBottom = player.active ? '6rem' : '';
		return () => {
			document.body.style.paddingBottom = '';
		};
	});

	const seekValue = $derived(dragging ?? (book ? player.position : player.time));
	const seekMax = $derived(book ? player.bookDuration : player.duration);
	const chapter = $derived(book ? book.chapters[player.chapterIndex] : undefined);

	function commitSeek(value: number) {
		dragging = null;
		if (book) player.seekBook(value);
		else player.seek(value);
	}

	async function toggleLike() {
		if (!item) return;
		const liked = !item.liked;
		player.markLiked(item.key, liked);
		try {
			await setLiked(token, item.key, liked);
		} catch {
			player.markLiked(item.key, !liked);
		}
	}

	$effect(() => {
		if (panel !== 'lyrics' || !item || lyrics?.key === item.key) return;
		const key = item.key;
		lyricsFailed = false;
		fetchLyrics(token, key)
			.then((l) => (lyrics = { key, lines: l.kind === 'lrc' ? parseLrc(l.text) : [], plain: l.kind === 'lrc' ? null : l.text }))
			.catch(() => {
				lyrics = { key, lines: [], plain: null };
				lyricsFailed = true;
			});
	});
	const lyricLine = $derived(lyrics && item && lyrics.key === item.key ? currentLine(lyrics.lines, player.time) : -1);

	const SLEEP = [5, 15, 30, 45, 60] as const;
	let sleepChoice = $state('off');
	function onSleep() {
		player.setSleep(sleepChoice === 'off' ? null : sleepChoice === 'chapter' ? 'chapter' : Number(sleepChoice));
	}
	$effect(() => {
		if (player.sleep === null) sleepChoice = 'off';
	});

	const icon = 'grid size-9 shrink-0 place-items-center rounded-full text-neutral-300 hover:bg-white/10 hover:text-gold disabled:opacity-40';
</script>

{#if player.active && item}
	<div class="fixed inset-x-0 bottom-0 z-40 border-t border-white/10 bg-base/95 shadow-2xl backdrop-blur" role="region" aria-label={t('player.region')}>
		{#if panel !== 'none'}
			<div class="max-h-[50vh] overflow-y-auto border-b border-white/10 px-4 py-3 md:px-8">
				{#if panel === 'queue'}
					<div class="mb-2 flex items-center justify-between">
						<h2 class="text-sm font-semibold text-neutral-100">{book ? t('player.chapters') : t('player.queue')}</h2>
						{#if !book}<button type="button" class="text-xs text-neutral-400 hover:text-red-400" onclick={() => player.clear()}>{t('player.clear')}</button>{/if}
					</div>
					{#if book}
						<ol class="flex flex-col">
							{#each book.chapters as c, i (i)}
								<li>
									<button type="button" class="flex w-full items-center gap-3 rounded px-2 py-1.5 text-left text-sm hover:bg-white/5 {i === player.chapterIndex ? 'text-gold' : 'text-neutral-200'}" onclick={() => player.seekBook(c.start_seconds)}>
										<span class="w-14 shrink-0 text-xs text-neutral-500 tabular-nums">{clock(c.start_seconds)}</span>
										<span class="min-w-0 flex-1 truncate">{c.title}</span>
									</button>
								</li>
							{/each}
						</ol>
					{:else}
						<ol class="flex flex-col">
							{#each player.upNext as entry (entry.at + ':' + entry.item.key)}
								<li class="group flex items-center gap-2 rounded px-2 py-1 {entry.at === player.at ? 'bg-white/10' : 'hover:bg-white/5'}">
									<button type="button" class="flex min-w-0 flex-1 items-center gap-3 text-left text-sm" onclick={() => player.jumpTo(entry.at)}>
										<span class="flex w-6 shrink-0 justify-end text-xs text-neutral-500 tabular-nums">{#if entry.at === player.at}<Icon name="play" class="size-3.5 text-gold" />{:else}{entry.at + 1}{/if}</span>
										<span class="min-w-0 flex-1 truncate {entry.at === player.at ? 'text-gold' : 'text-neutral-100'}">{entry.item.title}</span>
										<span class="hidden min-w-0 max-w-[30%] truncate text-xs text-neutral-400 sm:block">{entry.item.subtitle}</span>
										<span class="text-xs text-neutral-500 tabular-nums">{clock(entry.item.duration)}</span>
									</button>
									<button type="button" class={icon} disabled={entry.at === 0} aria-label={t('player.move_up')} onclick={() => player.move(entry.at, entry.at - 1)}><Icon name="chevron_left" class="size-4 rotate-90" /></button>
									<button type="button" class={icon} disabled={entry.at === player.upNext.length - 1} aria-label={t('player.move_down')} onclick={() => player.move(entry.at, entry.at + 1)}><Icon name="chevron_right" class="size-4 rotate-90" /></button>
									<button type="button" class={icon} aria-label={t('player.remove')} onclick={() => player.removeAt(entry.at)}><Icon name="close" class="size-4" /></button>
								</li>
							{/each}
						</ol>
					{/if}
				{:else}
					<h2 class="mb-2 text-sm font-semibold text-neutral-100">{t('player.lyrics')}</h2>
					{#if lyrics === null || lyrics.key !== item.key}
						<p class="text-sm text-neutral-500">{t('player.loading')}</p>
					{:else if lyricsFailed || (lyrics.lines.length === 0 && !lyrics.plain)}
						<p class="text-sm text-neutral-500">{t('player.no_lyrics')}</p>
					{:else if lyrics.plain}
						<p class="text-sm whitespace-pre-line text-neutral-200">{lyrics.plain}</p>
					{:else}
						<ol class="flex flex-col gap-1">
							{#each lyrics.lines as line, i (i)}
								<li>
									<button type="button" class="text-left text-sm {i === lyricLine ? 'font-semibold text-gold' : 'text-neutral-400 hover:text-neutral-200'}" onclick={() => player.seek(line.time)}>
										{#if line.text}{line.text}{:else}<Icon name="music" class="inline size-4 opacity-60" />{/if}
									</button>
								</li>
							{/each}
						</ol>
					{/if}
				{/if}
			</div>
		{/if}

		<div class="flex items-center gap-3 px-3 py-2 md:px-6">
			<!-- What plays -->
			<div class="flex min-w-0 flex-1 items-center gap-3 md:w-72 md:flex-none">
				<div class="size-12 shrink-0 overflow-hidden rounded bg-surface">
					{#if cover && !brokenCover}
						<img src={cover} alt="" class="size-full object-cover" onerror={() => (brokenCover = true)} />
					{:else}
						<div class="grid size-full place-items-center text-neutral-500"><Icon name={book ? 'headphones' : 'music'} class="size-6" /></div>
					{/if}
				</div>
				<div class="min-w-0">
					{#if book}
						<a href={resolve('/audiobook/[id]', { id: book.book.id })} class="block truncate text-sm font-medium text-neutral-100 hover:text-gold">{book.book.title}</a>
						<p class="truncate text-xs text-neutral-400">{chapter?.title ?? book.book.author ?? ''}</p>
					{:else}
						{#if item.albumId}
							<a href={resolve('/music/album/[id]', { id: item.albumId })} class="block truncate text-sm font-medium text-neutral-100 hover:text-gold">{item.title}</a>
						{:else}
							<p class="truncate text-sm font-medium text-neutral-100">{item.title}</p>
						{/if}
						{#if item.artistId}
							<a href={resolve('/music/artist/[id]', { id: item.artistId })} class="block truncate text-xs text-neutral-400 hover:text-gold">{item.subtitle}</a>
						{/if}
					{/if}
					{#if player.failed}<p class="text-xs text-red-400" role="alert">{t('player.audio_failed')}</p>{/if}
				</div>
				{#if !book}
					<button type="button" class={icon} aria-pressed={item.liked} aria-label={item.liked ? t('player.unlike') : t('player.like')} onclick={toggleLike}>
						<Icon name={item.liked ? 'heart_filled' : 'heart'} class="size-5 {item.liked ? 'text-gold' : ''}" />
					</button>
				{/if}
			</div>

			<!-- Transport and the seek bar -->
			<div class="flex flex-col items-center gap-0.5 md:flex-1">
				<div class="flex items-center gap-1">
					{#if book}
						<button type="button" class="{icon} hidden sm:grid" aria-label={t('player.back_by', { s: player.skipBack })} onclick={() => player.skip(-player.skipBack)}>
							<Icon name="rewind" class="size-5" />
						</button>
					{:else}
						<button type="button" class="{icon} hidden sm:grid {player.shuffle ? 'text-gold' : ''}" aria-pressed={player.shuffle} aria-label={t('player.shuffle')} onclick={() => player.toggleShuffle()}>
							<Icon name="shuffle" class="size-5" />
						</button>
					{/if}
					<button type="button" class={icon} aria-label={book ? t('player.previous_chapter') : t('player.previous')} onclick={() => player.previous()}><Icon name="previous" class="size-5" /></button>
					<button type="button" class="grid size-11 place-items-center rounded-full bg-gold text-black hover:bg-gold/90" aria-label={player.playing ? t('player.pause') : t('player.play')} onclick={() => player.toggle()}>
						<Icon name={player.playing ? 'pause' : 'play'} class="size-6" />
					</button>
					<button type="button" class={icon} aria-label={book ? t('player.next_chapter') : t('player.next')} onclick={() => (book ? player.nextChapter() : player.next())}><Icon name="next" class="size-5" /></button>
					{#if book}
						<button type="button" class="{icon} hidden sm:grid" aria-label={t('player.forward_by', { s: player.skipForward })} onclick={() => player.skip(player.skipForward)}>
							<Icon name="forward" class="size-5" />
						</button>
					{:else}
						<button type="button" class="{icon} relative hidden sm:grid {player.repeat !== 'off' ? 'text-gold' : ''}" aria-label={t(`player.repeat_${player.repeat}`)} onclick={() => player.cycleRepeat()}>
							<Icon name="repeat" class="size-5" />
							{#if player.repeat === 'one'}<span class="absolute right-1 bottom-1 text-[10px] font-bold">1</span>{/if}
						</button>
					{/if}
				</div>
				<div class="hidden w-full max-w-xl items-center gap-2 text-xs text-neutral-400 tabular-nums md:flex">
					<span class="w-14 text-right">{clock(seekValue)}</span>
					<input
						type="range"
						class="h-1 flex-1 accent-gold"
						min="0"
						max={Math.max(seekMax, 1)}
						step="1"
						value={seekValue}
						aria-label={t('player.seek')}
						oninput={(e) => (dragging = Number(e.currentTarget.value))}
						onchange={(e) => commitSeek(Number(e.currentTarget.value))}
					/>
					<span class="w-14">{clock(seekMax)}</span>
				</div>
			</div>

			<!-- Side controls -->
			<div class="flex items-center gap-1 md:w-72 md:justify-end">
				{#if book}
					<label class="hidden items-center gap-1 text-xs text-neutral-400 lg:flex">
						<span class="sr-only">{t('player.speed')}</span>
						<select class="rounded border border-neutral-700 bg-black px-1 py-1 text-xs text-neutral-100" value={player.speed} onchange={(e) => player.setSpeed(Number(e.currentTarget.value))} aria-label={t('player.speed')}>
							{#each SPEEDS as s (s)}<option value={s}>{`${s}×`}</option>{/each}
						</select>
					</label>
					<label class="hidden items-center gap-1 lg:flex">
						<Icon name="moon" class="size-4 {player.sleep ? 'text-gold' : 'text-neutral-400'}" />
						<select class="rounded border border-neutral-700 bg-black px-1 py-1 text-xs text-neutral-100" bind:value={sleepChoice} onchange={onSleep} aria-label={t('player.sleep')}>
							<option value="off">{t('player.sleep_off')}</option>
							{#each SLEEP as m (m)}<option value={String(m)}>{t('player.sleep_minutes', { m })}</option>{/each}
							<option value="chapter">{t('player.sleep_chapter')}</option>
						</select>
					</label>
				{:else if item.hasLyrics}
					<button type="button" class="{icon} {panel === 'lyrics' ? 'text-gold' : ''}" aria-pressed={panel === 'lyrics'} aria-label={t('player.lyrics')} onclick={() => (panel = panel === 'lyrics' ? 'none' : 'lyrics')}>
						<Icon name="subtitles" class="size-5" />
					</button>
				{/if}
				<button type="button" class="{icon} {panel === 'queue' ? 'text-gold' : ''}" aria-pressed={panel === 'queue'} aria-label={book ? t('player.chapters') : t('player.queue')} onclick={() => (panel = panel === 'queue' ? 'none' : 'queue')}>
					<Icon name="queue" class="size-5" />
				</button>
				<button type="button" class="{icon} hidden md:grid" aria-label={player.muted ? t('player.unmute') : t('player.mute')} onclick={() => player.toggleMute()}>
					<Icon name={player.muted || player.volume === 0 ? 'muted' : player.volume < 0.5 ? 'volume_low' : 'volume'} class="size-5" />
				</button>
				<input type="range" class="hidden h-1 w-24 accent-gold md:block" min="0" max="1" step="0.05" value={player.muted ? 0 : player.volume} aria-label={t('player.volume')} oninput={(e) => player.setVolume(Number(e.currentTarget.value))} />
				<button type="button" class={icon} aria-label={t('player.close')} onclick={() => player.clear()}><Icon name="close" class="size-5" /></button>
			</div>
		</div>
	</div>
{/if}
