<!--
  Faza 28 — the e-book reader: one shell (toolbar, contents, search,
  bookmarks and notes, settings, position) around the reader for the
  file's format. The position is saved on the server for the account
  (every few seconds and when leaving), so another device continues
  from there; the look (theme, font, size) is remembered in this browser.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { player } from '$lib/player/player.svelte';
	import { addAnnotation, deleteAnnotation, fetchEbook, fileUrl, loadSettings, saveReading, storeSettings, type EbookDetail, type ReaderSettings } from '$lib/ebooks/api';
	import type { Location, ReaderApi, SearchHit, TocEntry } from '$lib/ebooks/readers/types';
	import EpubReader from '$lib/ebooks/readers/EpubReader.svelte';
	import PdfReader from '$lib/ebooks/readers/PdfReader.svelte';
	import ComicReader from '$lib/ebooks/readers/ComicReader.svelte';
	import HtmlReader from '$lib/ebooks/readers/HtmlReader.svelte';
	import ErrorFallback from '$lib/navigation/ErrorFallback.svelte';
	import { reportBoundaryError, reportClientError } from '$lib/logs/clientLog';

	let token = $state('');
	let detail = $state<EbookDetail | null>(null);
	// Faza 33: was `failed`, which the error boundary's `{#snippet failed}`
	// shadowed inside the boundary: every reader's onerror wrote to the
	// snippet and the page stayed on an empty reader without a message.
	let readerError = $state<string | null>(null);
	/** Bumped by "Spróbuj ponownie": the reader mounts again. */
	let attempt = $state(0);
	/** A reader that shows nothing in this time is an error (Faza 33). */
	const READER_TIMEOUT_MS = 30_000;
	let settings = $state<ReaderSettings>(loadSettings());
	let reader = $state<ReaderApi | null>(null);
	let location = $state<Location | null>(null);
	let toc = $state<TocEntry[]>([]);
	let panel = $state<'none' | 'toc' | 'search' | 'notes' | 'settings'>('none');
	let query = $state('');
	let hits = $state<SearchHit[] | null>(null);
	let searching = $state(false);
	let selection = $state<{ locator: string; quote: string } | null>(null);
	let note = $state('');
	let saveTimer: ReturnType<typeof setTimeout> | undefined;

	const fileId = $derived(page.params.file ?? '');
	const file = $derived(detail?.files.find((f) => f.id === fileId) ?? null);
	/** Converted files: DJVU becomes PDF, the rest EPUB. */
	const kind = $derived(file ? (file.reader === 'convert' ? (file.format === 'djvu' ? 'pdf' : 'epub') : file.reader) : null);
	const url = $derived(file ? fileUrl(file.id, file.reader === 'convert' ? 'epub' : 'content', token) : '');
	const start = $derived(detail?.progress && detail.progress.file_id === fileId ? detail.progress.locator : null);
	const highlights = $derived((detail?.annotations ?? []).filter((a) => a.kind === 'highlight').map((a) => ({ id: a.id, locator: a.locator, color: a.color ?? null })));

	$effect(() => {
		const id = page.params.id ?? '';
		// Faza 32: read the session into a local; reading `token` after
		// writing it made this effect run twice (two identical requests).
		const session = getSessionCookieClientSide() ?? '';
		token = session;
		untrack(() => player.pause());
		let alive = true;
		fetchEbook(session, id)
			.then((d) => alive && (detail = d))
			.catch(() => alive && (readerError = 'load_failed'));
		return () => {
			alive = false;
		};
	});

	$effect(() => storeSettings($state.snapshot(settings)));

	// Faza 33: the reader must show something (its first position) or an
	// error within 30 s, never an endless empty page.
	let watchdog: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		if (!file || readerError) return;
		void attempt;
		const which = `${file.format}/${kind}`;
		watchdog = setTimeout(() => {
			if (location) return;
			readerError = 'timeout';
			reportClientError({ level: 'warn', kind: 'reader_timeout', message: `the ${which} reader showed nothing in ${READER_TIMEOUT_MS / 1000} s` });
		}, READER_TIMEOUT_MS);
		return () => clearTimeout(watchdog);
	});

	function retry() {
		readerError = null;
		location = null;
		attempt += 1;
	}

	function save(keepalive = false) {
		if (!detail || !location) return;
		void saveReading(token, detail.book.id, { file_id: fileId, locator: location.locator, fraction: location.fraction, finished: location.fraction >= 0.999 ? true : undefined }, keepalive).catch(() => undefined);
	}

	function onlocation(next: Location) {
		location = next;
		clearTimeout(watchdog);
		clearTimeout(saveTimer);
		saveTimer = setTimeout(() => save(), 3000);
	}

	$effect(() => {
		const leave = () => save(true);
		window.addEventListener('pagehide', leave);
		return () => {
			window.removeEventListener('pagehide', leave);
			clearTimeout(saveTimer);
			save(true);
		};
	});

	function onkey(event: KeyboardEvent) {
		if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement || event.target instanceof HTMLSelectElement) return;
		const rtl = kind === 'comic' && settings.rtl === true;
		const forward = event.key === 'ArrowRight' || event.key === 'PageDown' || event.key === ' ';
		const back = event.key === 'ArrowLeft' || event.key === 'PageUp';
		if (!forward && !back) return;
		if (forward !== rtl) reader?.next();
		else reader?.prev();
	}

	async function runSearch(event: SubmitEvent) {
		event.preventDefault();
		if (!reader || query.trim().length < 2) return;
		searching = true;
		try {
			hits = await reader.search(query);
		} finally {
			searching = false;
		}
	}

	async function addBookmark() {
		if (!detail || !location) return;
		try {
			const row = await addAnnotation(token, detail.book.id, { kind: 'bookmark', locator: location.locator, note: note.trim() || null, quote: location.label });
			detail.annotations = [...detail.annotations, row];
			note = '';
		} catch {
			readerError = null;
		}
	}

	async function addHighlight(color: string) {
		if (!detail || !selection) return;
		try {
			const row = await addAnnotation(token, detail.book.id, { kind: 'highlight', locator: selection.locator, quote: selection.quote, note: note.trim() || null, color });
			detail.annotations = [...detail.annotations, row];
			selection = null;
			note = '';
		} catch {
			/* the selection stays for another try */
		}
	}

	async function removeAnnotation(id: string) {
		if (!detail) return;
		try {
			await deleteAnnotation(token, id);
			detail.annotations = detail.annotations.filter((a) => a.id !== id);
		} catch {
			/* kept */
		}
	}

	const icon = 'grid size-9 place-items-center rounded-full text-neutral-300 hover:bg-white/10 hover:text-gold';
	const field = 'rounded-md border border-neutral-700 bg-black px-2 py-1.5 text-sm text-neutral-100 focus:border-gold';
</script>

<svelte:window onkeydown={onkey} />
<svelte:head><title>{detail?.book.title ?? t('ebooks.reader')}</title></svelte:head>

<div class="fixed inset-0 z-30 flex flex-col bg-base pt-16">
	<header class="flex items-center gap-2 border-b border-white/10 px-3 py-1.5">
		<a href={resolve('/ebook/[id]', { id: page.params.id ?? '' })} class={icon} aria-label={t('ebooks.back')}><Icon name="back" class="size-5" /></a>
		<p class="min-w-0 flex-1 truncate text-sm text-neutral-200">{detail?.book.title ?? ''}</p>
		<span class="text-xs text-neutral-400 tabular-nums">{location?.label ?? ''}</span>
		{#each [['toc', 'menu', 'ebooks.toc'], ['search', 'search', 'ebooks.search_in_book'], ['notes', 'bookmark', 'ebooks.annotations'], ['settings', 'tune', 'ebooks.settings']] as [id, ic, label] (id)}
			<button type="button" class="{icon} {panel === id ? 'text-gold' : ''}" aria-pressed={panel === id} aria-label={t(label)} onclick={() => (panel = panel === id ? 'none' : (id as typeof panel))}>
				<Icon name={ic as 'menu'} class="size-5" />
			</button>
		{/each}
	</header>

	<div class="relative flex min-h-0 flex-1">
		<div class="relative min-w-0 flex-1">
			{#if readerError}
				<div class="flex flex-col items-start gap-3 p-6" role="alert" data-testid="reader-error">
					<p class="text-sm text-red-400">{t(`ebooks.errors.${readerError}`)}</p>
					<div class="flex flex-wrap gap-2">
						<button type="button" class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black" onclick={retry}>{t('common.retry')}</button>
						{#if file}
							<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- an API file download, not a page -->
							<a class="rounded-md px-4 py-2 text-sm text-neutral-200 ring-1 ring-white/15 hover:text-gold" href={fileUrl(file.id, 'download', token)} download={file.name}>{t('ebooks.download_original')}</a>
						{/if}
					</div>
				</div>
			{:else if !detail || !file}
				<p class="p-6 text-sm text-neutral-500">{t('player.loading')}</p>
			{:else}
				<svelte:boundary onerror={(error) => reportBoundaryError(error, `reader ${kind}`)}>
				{#key `${fileId}|${kind}|${attempt}`}
					{#if kind === 'epub'}
						<EpubReader bind:this={reader} {url} {token} {settings} {start} {onlocation} ontoc={(x) => (toc = x)} onerror={(c) => (readerError = c)} onselect={(s) => (selection = s)} {highlights} />
					{:else if kind === 'pdf'}
						<PdfReader bind:this={reader} {url} {token} {settings} {start} {onlocation} ontoc={(x) => (toc = x)} onerror={(c) => (readerError = c)} />
					{:else if kind === 'comic'}
						<ComicReader bind:this={reader} {url} {token} {settings} {start} {onlocation} ontoc={(x) => (toc = x)} onerror={(c) => (readerError = c)} />
					{:else if kind === 'html' || kind === 'text'}
						<HtmlReader bind:this={reader} {url} {token} {settings} {start} {onlocation} ontoc={(x) => (toc = x)} onerror={(c) => (readerError = c)} text={kind === 'text'} />
					{:else}
						<p class="p-6 text-sm text-neutral-400">{t('ebooks.errors.not_readable')}</p>
					{/if}
				{/key}
					{#snippet failed(_error, reset)}<ErrorFallback {reset} />{/snippet}
				</svelte:boundary>
				{#if kind !== 'comic'}
					<button type="button" class="absolute top-1/2 left-1 hidden size-10 -translate-y-1/2 place-items-center rounded-full bg-black/40 text-neutral-200 hover:text-gold md:grid" aria-label={t('ebooks.previous_page')} onclick={() => reader?.prev()}><Icon name="chevron_left" class="size-6" /></button>
					<button type="button" class="absolute top-1/2 right-1 hidden size-10 -translate-y-1/2 place-items-center rounded-full bg-black/40 text-neutral-200 hover:text-gold md:grid" aria-label={t('ebooks.next_page')} onclick={() => reader?.next()}><Icon name="chevron_right" class="size-6" /></button>
				{/if}
				{#if selection}
					<div class="absolute inset-x-0 bottom-3 mx-auto flex w-fit max-w-[95%] flex-wrap items-center gap-2 rounded-lg border border-white/10 bg-base/95 px-3 py-2 shadow-xl">
						<input class="{field} w-48" maxlength="4000" placeholder={t('ebooks.note_optional')} aria-label={t('ebooks.note')} bind:value={note} />
						{#each ['yellow', 'green', 'blue', 'pink'] as color (color)}
							<button type="button" class="size-6 rounded-full ring-1 ring-white/20" style="background: {({ yellow: '#facc15', green: '#4ade80', blue: '#60a5fa', pink: '#f472b6' } as Record<string, string>)[color]}" aria-label={t(`ebooks.colors.${color}`)} onclick={() => addHighlight(color)}></button>
						{/each}
						<button type="button" class="text-xs text-neutral-400" onclick={() => (selection = null)}>{t('music.cancel')}</button>
					</div>
				{/if}
			{/if}
		</div>

		{#if panel !== 'none'}
			<aside class="absolute inset-y-0 right-0 z-10 w-80 max-w-full overflow-y-auto border-l border-white/10 bg-base p-4 shadow-2xl md:static">
				{#if panel === 'toc'}
					<h2 class="mb-2 text-sm font-semibold text-neutral-100">{t('ebooks.toc')}</h2>
					{#if toc.length === 0}<p class="text-sm text-neutral-500">{t('ebooks.no_toc')}</p>{/if}
					<ol>
						{#each toc as entry, i (i)}
							<li><button type="button" class="block w-full truncate rounded px-2 py-1 text-left text-sm text-neutral-200 hover:bg-white/5" style="padding-left: {0.5 + entry.depth}rem" onclick={() => reader?.goTo(entry.locator)}>{entry.label}</button></li>
						{/each}
					</ol>
				{:else if panel === 'search'}
					<form class="flex gap-2" onsubmit={runSearch}>
						<input type="search" class="{field} min-w-0 flex-1" bind:value={query} placeholder={t('ebooks.search_placeholder')} aria-label={t('ebooks.search_in_book')} />
						<button type="submit" class="rounded-md bg-gold px-3 text-sm text-black">{t('ebooks.find')}</button>
					</form>
					{#if searching}<p class="mt-3 text-sm text-neutral-500">{t('ebooks.searching')}</p>
					{:else if hits !== null && hits.length === 0}<p class="mt-3 text-sm text-neutral-500">{kind === 'comic' ? t('ebooks.no_search_comic') : t('ebooks.no_hits')}</p>
					{:else if hits}
						<ol class="mt-3 flex flex-col gap-1">
							{#each hits as hit, i (i)}<li><button type="button" class="w-full rounded px-2 py-1 text-left text-xs text-neutral-300 hover:bg-white/5" onclick={() => reader?.goTo(hit.locator)}>{hit.excerpt}</button></li>{/each}
						</ol>
					{/if}
				{:else if panel === 'notes'}
					<div class="flex gap-2">
						<input class="{field} min-w-0 flex-1" maxlength="4000" placeholder={t('ebooks.note_optional')} aria-label={t('ebooks.note')} bind:value={note} />
						<button type="button" class="rounded-md bg-gold px-3 text-sm text-black" disabled={!location} onclick={addBookmark}>{t('ebooks.add_bookmark')}</button>
					</div>
					{#if kind === 'epub'}<p class="mt-2 text-xs text-neutral-500">{t('ebooks.highlight_hint')}</p>{/if}
					<ul class="mt-3 flex flex-col gap-1">
						{#each detail?.annotations ?? [] as a (a.id + a.kind)}
							<li class="flex items-start gap-2 rounded px-2 py-1 hover:bg-white/5">
								<button type="button" class="min-w-0 flex-1 text-left text-sm text-neutral-200" onclick={() => reader?.goTo(a.locator)}>
									<span class="text-xs text-gold">{t(`ebooks.kind.${a.kind}`)}</span>
									{#if a.quote}<span class="block truncate text-neutral-300 italic">{a.quote}</span>{/if}
									{#if a.note}<span class="block text-xs text-neutral-400">{a.note}</span>{/if}
								</button>
								<button type="button" class="text-neutral-500 hover:text-red-400" aria-label={t('ebooks.delete_annotation')} onclick={() => removeAnnotation(a.id)}><Icon name="trash" class="size-4" /></button>
							</li>
						{:else}
							<li class="text-sm text-neutral-500">{t('ebooks.no_annotations')}</li>
						{/each}
					</ul>
				{:else}
					<div class="flex flex-col gap-3 text-sm text-neutral-300">
						<label class="flex items-center justify-between gap-2">{t('ebooks.theme')}
							<select class={field} bind:value={settings.theme}>{#each ['light', 'dark', 'sepia'] as th (th)}<option value={th}>{t(`ebooks.themes.${th}`)}</option>{/each}</select>
						</label>
						<label class="flex items-center justify-between gap-2">{t('ebooks.flow')}
							<select class={field} bind:value={settings.flow}><option value="paginated">{t('ebooks.flow_paginated')}</option><option value="scrolled">{t('ebooks.flow_scrolled')}</option></select>
						</label>
						{#if kind === 'epub' || kind === 'html' || kind === 'text'}
							<label class="flex items-center justify-between gap-2">{t('ebooks.font')}
								<select class={field} bind:value={settings.font}><option value="serif">{t('ebooks.font_serif')}</option><option value="sans">{t('ebooks.font_sans')}</option></select>
							</label>
							<label class="flex flex-col gap-1">{t('ebooks.font_size', { n: settings.fontSize })}<input type="range" min="70" max="200" step="10" bind:value={settings.fontSize} class="accent-gold" /></label>
							<label class="flex flex-col gap-1">{t('ebooks.line_height', { n: settings.lineHeight })}<input type="range" min="1" max="2.4" step="0.1" bind:value={settings.lineHeight} class="accent-gold" /></label>
						{/if}
						{#if kind === 'pdf' || kind === 'comic'}
							<label class="flex items-center justify-between gap-2">{t('ebooks.fit')}
								<select class={field} bind:value={settings.fit}><option value="width">{t('ebooks.fit_width')}</option><option value="height">{t('ebooks.fit_height')}</option></select>
							</label>
						{/if}
						{#if kind === 'comic'}
							<label class="flex items-center justify-between gap-2">{t('ebooks.direction')}
								<select class={field} value={settings.rtl === null ? 'auto' : settings.rtl ? 'rtl' : 'ltr'} onchange={(e) => (settings.rtl = e.currentTarget.value === 'auto' ? null : e.currentTarget.value === 'rtl')}>
									<option value="auto">{t('ebooks.direction_auto')}</option><option value="ltr">{t('ebooks.direction_ltr')}</option><option value="rtl">{t('ebooks.direction_rtl')}</option>
								</select>
							</label>
						{/if}
					</div>
				{/if}
			</aside>
		{/if}
	</div>
</div>
