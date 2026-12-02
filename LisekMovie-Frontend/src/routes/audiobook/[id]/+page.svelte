<!--
  Faza 28 — one audiobook: cover and details, play / continue, chapters,
  speed, skips, sleep timer, bookmarks with notes, "heard", and the
  administrator's metadata form. Playback itself is the shared player
  (`$lib/player`), so it goes on after leaving this page.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { player } from '$lib/player/player.svelte';
	import { clock, total } from '$lib/music/api';
	import {
		SPEEDS,
		addBookmark,
		bookCover,
		chapterAt,
		deleteBookmark,
		editBook,
		fetchBook,
		saveProgress,
		updateBookmark,
		type BookDetail,
		type BookEdit
	} from '$lib/audiobooks/api';

	let token = $state('');
	let detail = $state<BookDetail | null>(null);
	let failed = $state(false);
	let broken = $state(false);
	let note = $state('');
	let editingNote = $state<string | null>(null);
	let noteText = $state('');
	let error = $state<string | null>(null);
	let editing = $state(false);
	let form = $state<BookEdit>({ title: '' });
	let saving = $state(false);

	const isAdmin = $derived(page.data.user?.is_admin === true);

	$effect(() => {
		const id = page.params.id ?? '';
		// Faza 32: read the session into a local; reading `token` after
		// writing it made this effect run twice (two identical requests).
		const session = getSessionCookieClientSide() ?? '';
		token = session;
		let alive = true;
		detail = null;
		failed = false;
		fetchBook(session, id)
			.then((d) => alive && (detail = d))
			.catch(() => alive && (failed = true));
		return () => {
			alive = false;
		};
	});

	/** This book is the one in the player. */
	const mine = $derived(player.mode === 'book' && player.book?.book.id === detail?.book.id);
	const position = $derived(mine ? player.position : (detail?.book.position_seconds ?? 0));
	const chapterIndex = $derived(detail ? chapterAt(detail.chapters, position) : -1);
	const length = $derived(total(detail?.book.duration_seconds));
	const started = $derived((detail?.book.position_seconds ?? 0) > 0 && !detail?.book.finished);

	function play(at?: number) {
		if (!detail) return;
		if (mine && at === undefined) return player.toggle();
		if (mine && at !== undefined) return player.seekBook(at);
		player.playBook(detail, at);
	}

	async function bookmark(event: SubmitEvent) {
		event.preventDefault();
		if (!detail) return;
		const text = note.trim();
		if (text.length > 2000) return (error = 'audiobooks.note_too_long');
		try {
			const row = await addBookmark(token, detail.book.id, position, text || null);
			detail.bookmarks = [...detail.bookmarks, row].sort((a, b) => a.position_seconds - b.position_seconds);
			note = '';
			error = null;
		} catch {
			error = 'audiobooks.save_failed';
		}
	}

	async function saveNote(id: string) {
		if (!detail) return;
		const text = noteText.trim();
		if (text.length > 2000) return (error = 'audiobooks.note_too_long');
		try {
			await updateBookmark(token, id, text || null);
			detail.bookmarks = detail.bookmarks.map((b) => (b.id === id ? { ...b, note: text || null } : b));
			editingNote = null;
		} catch {
			error = 'audiobooks.save_failed';
		}
	}

	async function removeBookmark(id: string) {
		if (!detail) return;
		try {
			await deleteBookmark(token, id);
			detail.bookmarks = detail.bookmarks.filter((b) => b.id !== id);
		} catch {
			error = 'audiobooks.save_failed';
		}
	}

	function toggleFinished() {
		if (!detail) return;
		const value = !detail.book.finished;
		if (mine) player.setFinished(value);
		else void saveProgress(token, detail.book.id, value ? detail.book.duration_seconds : 0, { finished: value }).catch(() => (error = 'audiobooks.save_failed'));
		detail.book.finished = value;
		if (!value && !mine) detail.book.position_seconds = 0;
	}

	function openEdit() {
		if (!detail) return;
		const b = detail.book;
		form = { title: b.title, author: b.author, narrator: b.narrator, series: b.series, series_index: b.series_index, year: b.year, description: b.description, genre: b.genre };
		editing = true;
	}

	async function saveEdit(event: SubmitEvent) {
		event.preventDefault();
		if (!detail) return;
		if (!form.title.trim()) return (error = 'audiobooks.title_required');
		if (form.year !== null && form.year !== undefined && (form.year < 1000 || form.year > 2200)) return (error = 'audiobooks.year_invalid');
		saving = true;
		try {
			const saved = await editBook(token, detail.book.id, { ...form, year: form.year || null, series_index: form.series_index ?? null });
			Object.assign(detail.book, saved);
			editing = false;
			error = null;
		} catch {
			error = 'audiobooks.save_failed';
		} finally {
			saving = false;
		}
	}

	const button = 'flex items-center gap-2 rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim';
	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold';
</script>

<svelte:head><title>{detail?.book.title ?? t('audiobooks.book')}</title></svelte:head>

<main class="mx-auto min-h-screen max-w-5xl bg-base px-4 pt-24 pb-10 md:px-8">
	{#if failed}
		<p class="text-sm text-red-400" role="alert">{t('audiobooks.book_failed')}</p>
	{:else if detail === null}
		<div class="flex gap-6" aria-busy="true"><div class="size-48 animate-pulse rounded-lg bg-surface"></div><div class="h-8 w-64 animate-pulse rounded bg-surface"></div></div>
	{:else}
		{@const book = detail.book}
		<header class="flex flex-col gap-6 sm:flex-row">
			<div class="size-48 shrink-0 overflow-hidden rounded-lg bg-surface shadow-xl md:size-60">
				{#if book.has_cover && !broken}
					<img src={bookCover(book.id, token)} alt="" class="size-full object-cover" onerror={() => (broken = true)} />
				{:else}
					<div class="grid size-full place-items-center text-neutral-600"><Icon name="headphones" class="size-16" /></div>
				{/if}
			</div>
			<div class="min-w-0 flex-1">
				<h1 class="text-3xl font-bold text-neutral-50">{book.title}</h1>
				{#if book.author}<p class="mt-1 text-neutral-300">{book.author}</p>{/if}
				<dl class="mt-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
					{#if book.narrator}<dt class="text-neutral-500">{t('audiobooks.narrator')}</dt><dd class="text-neutral-200">{book.narrator}</dd>{/if}
					{#if book.series}<dt class="text-neutral-500">{t('audiobooks.series')}</dt><dd class="text-neutral-200">{book.series}{book.series_index !== null && book.series_index !== undefined ? ` #${book.series_index}` : ''}</dd>{/if}
					{#if book.year}<dt class="text-neutral-500">{t('audiobooks.year')}</dt><dd class="text-neutral-200">{book.year}</dd>{/if}
					<dt class="text-neutral-500">{t('audiobooks.length')}</dt><dd class="text-neutral-200">{length.h > 0 ? t('music.hours_minutes', length) : t('music.minutes', length)}</dd>
					{#if position > 0}<dt class="text-neutral-500">{t('audiobooks.position')}</dt><dd class="text-neutral-200 tabular-nums">{clock(position)}{chapterIndex >= 0 ? ` · ${detail.chapters[chapterIndex].title}` : ''}</dd>{/if}
				</dl>
				<div class="mt-4 flex flex-wrap gap-2">
					<button type="button" class="flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black" onclick={() => play()}>
						<Icon name={mine && player.playing ? 'pause' : 'play'} class="size-4" />
						{mine && player.playing ? t('player.pause') : started || mine ? t('audiobooks.continue') : t('audiobooks.listen')}
					</button>
					{#if started}<button type="button" class={button} onclick={() => play(0)}><Icon name="replay" class="size-4" />{t('audiobooks.from_start')}</button>{/if}
					<button type="button" class={button} aria-pressed={book.finished} onclick={toggleFinished}><Icon name="check" class="size-4" />{book.finished ? t('audiobooks.unmark_heard') : t('audiobooks.mark_heard')}</button>
					{#if isAdmin}<button type="button" class={button} onclick={openEdit}>{t('audiobooks.edit')}</button>{/if}
				</div>
				{#if mine}
					<div class="mt-4 flex flex-wrap items-center gap-3 text-sm text-neutral-300">
						<button type="button" class={button} onclick={() => player.skip(-player.skipBack)}><Icon name="rewind" class="size-4" />{`-${player.skipBack}s`}</button>
						<button type="button" class={button} onclick={() => player.skip(player.skipForward)}><Icon name="forward" class="size-4" />{`+${player.skipForward}s`}</button>
						<label class="flex items-center gap-2">
							{t('player.speed')}
							<select class={field} value={player.speed} onchange={(e) => player.setSpeed(Number(e.currentTarget.value))}>
								{#each SPEEDS as s (s)}<option value={s}>{`${s}×`}</option>{/each}
							</select>
						</label>
						<label class="flex items-center gap-2">
							{t('audiobooks.skips')}
							<select class={field} value={`${player.skipBack}/${player.skipForward}`} onchange={(e) => { const [b, f] = e.currentTarget.value.split('/').map(Number); player.setSkips(b, f); }}>
								{#each ['10/10', '10/30', '15/30', '30/30', '30/60'] as s (s)}<option value={s}>{`-${s.split('/')[0]} / +${s.split('/')[1]}`}</option>{/each}
							</select>
						</label>
						{#if player.sleep}
							<span class="flex items-center gap-1 text-gold"><Icon name="moon" class="size-4" />{player.sleep.kind === 'chapter' ? t('player.sleep_chapter') : t('audiobooks.sleep_until', { time: new Date(player.sleep.until).toLocaleTimeString('pl-PL', { hour: '2-digit', minute: '2-digit' }) })}</span>
							<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={() => player.setSleep(null)}>{t('player.sleep_off')}</button>
						{:else}
							<span class="flex items-center gap-1"><Icon name="moon" class="size-4" />{t('player.sleep')}:</span>
							{#each [15, 30, 60] as m (m)}<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={() => player.setSleep(m)}>{t('player.sleep_minutes', { m })}</button>{/each}
							<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={() => player.setSleep('chapter')}>{t('player.sleep_chapter')}</button>
						{/if}
					</div>
				{/if}
			</div>
		</header>

		{#if error}<p class="mt-4 text-sm text-red-400" role="alert">{t(error)}</p>{/if}

		{#if editing}
			<form class="mt-6 grid gap-3 rounded-lg border border-white/10 p-4 sm:grid-cols-2" onsubmit={saveEdit}>
				<label class="flex flex-col gap-1 text-sm text-neutral-300 sm:col-span-2">{t('audiobooks.title')}<input class={field} maxlength="300" bind:value={form.title} required /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('audiobooks.author')}<input class={field} maxlength="300" bind:value={form.author} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('audiobooks.narrator')}<input class={field} maxlength="300" bind:value={form.narrator} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('audiobooks.series')}<input class={field} maxlength="300" bind:value={form.series} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('audiobooks.series_index')}<input class={field} type="number" step="0.1" min="0" bind:value={form.series_index} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('audiobooks.year')}<input class={field} type="number" min="1000" max="2200" bind:value={form.year} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('audiobooks.genre')}<input class={field} maxlength="100" bind:value={form.genre} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300 sm:col-span-2">{t('audiobooks.description')}<textarea class={field} rows="4" maxlength="20000" bind:value={form.description}></textarea></label>
				<p class="text-xs text-neutral-500 sm:col-span-2">{t('audiobooks.edit_hint')}</p>
				<div class="flex gap-2 sm:col-span-2">
					<button type="submit" disabled={saving} class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black disabled:opacity-50">{saving ? t('audiobooks.saving') : t('music.save')}</button>
					<button type="button" class={button} onclick={() => (editing = false)}>{t('music.cancel')}</button>
				</div>
			</form>
		{/if}

		{#if book.description}
			<p class="mt-6 max-w-3xl text-sm whitespace-pre-line text-neutral-300">{book.description}</p>
		{/if}

		<div class="mt-8 grid gap-8 md:grid-cols-2">
			<section>
				<h2 class="mb-2 text-lg font-semibold text-neutral-100">{t('player.chapters')}</h2>
				{#if detail.chapters.length === 0}
					<p class="text-sm text-neutral-500">{t('audiobooks.no_chapters')}</p>
				{:else}
					<ol class="flex flex-col">
						{#each detail.chapters as c, i (i)}
							<li>
								<button type="button" class="flex w-full items-center gap-3 rounded px-2 py-1.5 text-left text-sm hover:bg-white/5 {i === chapterIndex ? 'text-gold' : 'text-neutral-200'}" onclick={() => play(c.start_seconds)}>
									<span class="w-16 shrink-0 text-xs text-neutral-500 tabular-nums">{clock(c.start_seconds)}</span>
									<span class="min-w-0 flex-1 truncate">{c.title}</span>
								</button>
							</li>
						{/each}
					</ol>
				{/if}
			</section>

			<section>
				<h2 class="mb-2 text-lg font-semibold text-neutral-100">{t('audiobooks.bookmarks')}</h2>
				<form class="mb-3 flex gap-2" onsubmit={bookmark}>
					<input class="{field} min-w-0 flex-1" maxlength="2000" placeholder={t('audiobooks.note_placeholder')} aria-label={t('audiobooks.note')} bind:value={note} />
					<button type="submit" class="flex items-center gap-1 rounded-md bg-gold px-3 py-2 text-sm font-medium text-black"><Icon name="bookmark" class="size-4" />{t('audiobooks.add_bookmark', { time: clock(position) })}</button>
				</form>
				{#if detail.bookmarks.length === 0}
					<p class="text-sm text-neutral-500">{t('audiobooks.no_bookmarks')}</p>
				{:else}
					<ul class="flex flex-col gap-1">
						{#each detail.bookmarks as b (b.id)}
							<li class="flex items-start gap-2 rounded px-2 py-1.5 hover:bg-white/5">
								<button type="button" class="w-16 shrink-0 text-left text-xs text-gold tabular-nums" onclick={() => play(b.position_seconds)}>{clock(b.position_seconds)}</button>
								{#if editingNote === b.id}
									<form class="flex min-w-0 flex-1 gap-2" onsubmit={(e) => (e.preventDefault(), saveNote(b.id))}>
										<input class="{field} min-w-0 flex-1 py-1" maxlength="2000" bind:value={noteText} aria-label={t('audiobooks.note')} />
										<button type="submit" class="text-xs text-gold">{t('music.save')}</button>
									</form>
								{:else}
									<span class="min-w-0 flex-1 text-sm text-neutral-200">{b.note ?? t('audiobooks.no_note')}</span>
									<button type="button" class="text-xs text-neutral-400 hover:text-gold" onclick={() => ((editingNote = b.id), (noteText = b.note ?? ''))}>{t('audiobooks.edit_note')}</button>
								{/if}
								<button type="button" class="text-neutral-400 hover:text-red-400" aria-label={t('audiobooks.delete_bookmark')} onclick={() => removeBookmark(b.id)}><Icon name="trash" class="size-4" /></button>
							</li>
						{/each}
					</ul>
				{/if}
			</section>
		</div>
	{/if}
</main>
