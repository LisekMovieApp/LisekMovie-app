<!--
  Faza 28 — one e-book: cover and details, its formats (read in the
  browser, read after a server conversion, or download), the account's
  bookmarks and notes, "read", and the administrator's metadata form.
-->
<script lang="ts">
	import { sized, withVersion } from '$lib/media/api';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { deleteAnnotation, ebookCover, fetchEbook, fetchEbooks, fileUrl, saveReading, size, type Ebook, type EbookDetail, type ReaderFile } from '$lib/ebooks/api';
	import BookEditModal from '$lib/books/BookEditModal.svelte';

	let token = $state('');
	let detail = $state<EbookDetail | null>(null);
	let failed = $state(false);
	let broken = $state(false);
	let error = $state<string | null>(null);
	let editing = $state(false);
	/** Faza 33: books of the same library (to merge one in). */
	let others = $state<Ebook[]>([]);
	let coverVersion = $state(0);
	let reloads = $state(0);
	let shownId = '';
	const isAdmin = $derived(page.data.user?.is_admin === true);

	$effect(() => {
		const id = page.params.id ?? '';
		// Faza 32: read the session into a local; reading `token` after
		// writing it made this effect run twice (two identical requests).
		const session = getSessionCookieClientSide() ?? '';
		token = session;
		void reloads;
		// A reload after an edit keeps the page; another book clears it.
		if (id !== shownId) detail = null;
		shownId = id;
		let alive = true;
		failed = false;
		fetchEbook(session, id)
			.then((d) => alive && (detail = d))
			.catch(() => alive && (failed = true));
		return () => {
			alive = false;
		};
	});

	const readable = (f: ReaderFile) => f.reader !== 'download' && (f.reader !== 'convert' || f.convertible);
	const first = $derived(detail?.files.find((f) => f.id === detail?.progress?.file_id && readable(f)) ?? detail?.files.find(readable));

	async function toggleFinished() {
		if (!detail) return;
		const value = !detail.book.finished;
		try {
			await saveReading(token, detail.book.id, { file_id: detail.progress?.file_id ?? null, locator: detail.progress?.locator ?? '', fraction: value ? 1 : (detail.progress?.fraction ?? 0), finished: value });
			detail.book.finished = value;
		} catch {
			error = 'ebooks.save_failed';
		}
	}

	async function removeNote(id: string) {
		if (!detail) return;
		try {
			await deleteAnnotation(token, id);
			detail.annotations = detail.annotations.filter((a) => a.id !== id);
		} catch {
			error = 'ebooks.save_failed';
		}
	}

	function openEdit() {
		if (!detail) return;
		editing = true;
		const book = detail.book;
		fetchEbooks(token, book.library_id, 'all', 'title')
			.then((list) => (others = list.filter((b) => b.id !== book.id)))
			.catch(() => (others = []));
	}

	/** Faza 33: after an edit the book is read again (fields, cover, formats). */
	function reloadBook() {
		coverVersion = Date.now();
		reloads += 1;
	}

	const button = 'flex items-center gap-2 rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim';
</script>

<svelte:head><title>{detail?.book.title ?? t('ebooks.book')}</title></svelte:head>

<main class="mx-auto min-h-screen max-w-5xl bg-base px-4 pt-24 pb-10 md:px-8">
	{#if failed}
		<p class="text-sm text-red-400" role="alert">{t('ebooks.book_failed')}</p>
	{:else if detail === null}
		<div class="flex gap-6" aria-busy="true"><div class="h-64 w-44 animate-pulse rounded-lg bg-surface"></div><div class="h-8 w-64 animate-pulse rounded bg-surface"></div></div>
	{:else}
		{@const book = detail.book}
		<header class="flex flex-col gap-6 sm:flex-row">
			<div class="aspect-[2/3] w-44 shrink-0 overflow-hidden rounded-lg bg-surface shadow-xl md:w-52">
				{#if book.has_cover && !broken}
					<img {...sized(withVersion(ebookCover(book.id, token), coverVersion), 300)} alt="" class="size-full object-cover" onerror={() => (broken = true)} />
				{:else}
					<div class="grid size-full place-items-center p-4 text-center text-neutral-400"><Icon name="book" class="mb-2 size-10 text-neutral-600" />{book.title}</div>
				{/if}
			</div>
			<div class="min-w-0 flex-1">
				<h1 class="text-3xl font-bold text-neutral-50">{book.title}</h1>
				{#if book.author}<p class="mt-1 text-neutral-300">{book.author}</p>{/if}
				<dl class="mt-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
					{#if book.series}<dt class="text-neutral-500">{t('ebooks.series')}</dt><dd class="text-neutral-200">{book.series}{book.series_index !== null && book.series_index !== undefined ? ` #${book.series_index}` : ''}</dd>{/if}
					{#if book.year}<dt class="text-neutral-500">{t('ebooks.year')}</dt><dd class="text-neutral-200">{book.year}</dd>{/if}
					{#if book.language}<dt class="text-neutral-500">{t('ebooks.language')}</dt><dd class="text-neutral-200">{book.language}</dd>{/if}
					{#if book.publisher}<dt class="text-neutral-500">{t('ebooks.publisher')}</dt><dd class="text-neutral-200">{book.publisher}</dd>{/if}
					{#if book.isbn}<dt class="text-neutral-500">{t('ebooks.isbn')}</dt><dd class="text-neutral-200">{book.isbn}</dd>{/if}
					{#if (book.fraction ?? 0) > 0}<dt class="text-neutral-500">{t('ebooks.progress')}</dt><dd class="text-neutral-200">{`${Math.round((book.fraction ?? 0) * 100)}%`}</dd>{/if}
				</dl>
				<div class="mt-4 flex flex-wrap gap-2">
					{#if first}
						<a href={resolve('/ebook/[id]/read/[file]', { id: book.id, file: first.id })} class="flex items-center gap-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black"><Icon name="book" class="size-4" />{(book.fraction ?? 0) > 0 && !book.finished ? t('ebooks.continue') : t('ebooks.read')}</a>
					{/if}
					<button type="button" class={button} aria-pressed={book.finished} onclick={toggleFinished}><Icon name="check" class="size-4" />{book.finished ? t('ebooks.unmark_read') : t('ebooks.mark_read')}</button>
					{#if isAdmin}<button type="button" class={button} onclick={openEdit}>{t('ebooks.edit')}</button>{/if}
				</div>
			</div>
		</header>

		{#if error}<p class="mt-4 text-sm text-red-400" role="alert">{t(error)}</p>{/if}

		{#if editing}
			<BookEditModal
				kind="ebooks"
				book={detail.book}
				{token}
				coverUrl={detail.book.has_cover ? withVersion(ebookCover(detail.book.id, token), coverVersion) : null}
				files={detail.files}
				{others}
				onclose={() => (editing = false)}
				onsaved={reloadBook}
			/>
		{/if}

		{#if book.description}<p class="mt-6 max-w-3xl text-sm whitespace-pre-line text-neutral-300">{book.description}</p>{/if}

		<section class="mt-8">
			<h2 class="mb-2 text-lg font-semibold text-neutral-100">{t('ebooks.formats')}</h2>
			<ul class="flex flex-col gap-2">
				{#each detail.files as f (f.id)}
					<li class="flex flex-wrap items-center gap-3 rounded-lg border border-white/10 px-3 py-2">
						<span class="rounded bg-white/10 px-2 py-0.5 text-xs font-semibold text-neutral-200 uppercase">{f.format}</span>
						<span class="min-w-0 flex-1 truncate text-sm text-neutral-300" title={f.name}>{f.name}</span>
						<span class="text-xs text-neutral-500">{size(f.file_size)}{f.page_count ? ` · ${t('ebooks.pages', { n: f.page_count })}` : ''}</span>
						{#if readable(f)}
							<a class="text-sm text-gold hover:underline" href={resolve('/ebook/[id]/read/[file]', { id: detail.book.id, file: f.id })}>{f.reader === 'convert' ? t('ebooks.read_converted') : t('ebooks.read')}</a>
						{:else if f.reader === 'convert'}
							<span class="text-xs text-neutral-500">{t('ebooks.converter_missing')}</span>
						{/if}
						<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- an API file download, not a page -->
						<a class="text-sm text-neutral-300 hover:text-gold" href={fileUrl(f.id, 'download', token)} download={f.name}><Icon name="download" class="inline size-4" /> {t('ebooks.download')}</a>
					</li>
				{/each}
			</ul>
		</section>

		{#if detail.annotations.length > 0}
			<section class="mt-8">
				<h2 class="mb-2 text-lg font-semibold text-neutral-100">{t('ebooks.annotations')}</h2>
				<ul class="flex flex-col gap-1">
					{#each detail.annotations as a (a.id)}
						<li class="flex items-start gap-3 rounded px-2 py-1.5 hover:bg-white/5">
							<Icon name={a.kind === 'bookmark' ? 'bookmark' : 'info'} class="mt-0.5 size-4 text-gold" />
							<span class="min-w-0 flex-1 text-sm text-neutral-200">
								{#if a.quote}<q class="text-neutral-300 italic">{a.quote}</q>{/if}
								{#if a.note}<span class="block text-neutral-400">{a.note}</span>{/if}
								{#if !a.quote && !a.note}{t(`ebooks.kind.${a.kind}`)}{/if}
							</span>
							<button type="button" class="text-neutral-400 hover:text-red-400" aria-label={t('ebooks.delete_annotation')} onclick={() => removeNote(a.id)}><Icon name="trash" class="size-4" /></button>
						</li>
					{/each}
				</ul>
			</section>
		{/if}
	{/if}
</main>
