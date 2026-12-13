<!--
  Faza 33 — the administrator's editor of an audiobook or an e-book, the
  same way films are edited: the data (a field changed by hand is locked
  against later scans, "Przywróć z pliku" brings back what the files say),
  the cover (a file, a link fetched by the server, a picture from the
  folder or inside a file, back to the automatic one), an audiobook's
  chapters and an e-book's formats (the one opened first, split off,
  merge another book in). Ctrl+S saves the data tab.
-->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import { t } from '$lib/i18n';
	import Modal from '$lib/components/Modal.svelte';
	import ScrollTabs from '$lib/components/ScrollTabs.svelte';
	import Icon from '$lib/components/Icon.svelte';
	import { AdminApiError } from '$lib/admin/api';
	import {
		FIELDS,
		candidatePicture,
		changedFields,
		chaptersFrom,
		coverCandidates,
		coverFileProblem,
		coverFromLink,
		formOf,
		formatClock,
		mergeBooks,
		pickCover,
		resetCover,
		restoreChapters,
		saveBook,
		saveChapters,
		setDefaultFile,
		splitFile,
		uploadCover,
		validate,
		type BookForm,
		type BookKind,
		type ChapterRow,
		type CoverCandidate
	} from './edit';

	interface BookFile {
		id: string;
		format: string;
		name: string;
	}
	interface OtherBook {
		id: string;
		title: string;
		author?: string | null;
	}

	let {
		kind,
		book,
		token,
		coverUrl,
		chapters = [],
		duration = 0,
		files = [],
		others = [],
		onclose,
		onsaved
	}: {
		kind: BookKind;
		book: Record<string, unknown> & {
			id: string;
			locked_fields?: string[];
			custom_cover?: boolean;
			default_file_id?: string | null;
		};
		token: string;
		/** The current cover (or null when the book has none). */
		coverUrl: string | null;
		chapters?: { title: string; start_seconds: number }[];
		duration?: number;
		files?: BookFile[];
		/** E-books of the same library that can be merged in. */
		others?: OtherBook[];
		onclose: () => void;
		/** Something changed on the server: the page reloads the book. */
		onsaved: () => void;
	} = $props();

	type Tab = 'data' | 'cover' | 'chapters' | 'formats';
	const tabs = $derived<Tab[]>(
		kind === 'audiobooks' ? ['data', 'cover', 'chapters'] : ['data', 'cover', 'formats']
	);
	let tab = $state<Tab>('data');

	// svelte-ignore state_referenced_locally
	const original = formOf(kind, book);
	let form = $state<BookForm>({ ...original });
	// svelte-ignore state_referenced_locally
	let locked = $state<string[]>([...(book.locked_fields ?? [])]);
	let restore = $state<string[]>([]);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let changed = $state(false);

	// svelte-ignore state_referenced_locally
	let chapterRows = $state<ChapterRow[]>(
		chapters.map((c) => ({ title: c.title, start: formatClock(c.start_seconds) }))
	);
	let chaptersDirty = $state(false);

	const dirty = $derived(
		changedFields(kind, form, original).length > 0 || restore.length > 0 || chaptersDirty
	);

	function errorKey(caught: unknown): string {
		if (caught instanceof AdminApiError) {
			if (caught.code && `book_edit.server.${caught.code}` in KNOWN)
				return `book_edit.server.${caught.code}`;
			if (caught.status === 403) return 'book_edit.server.forbidden';
			if (caught.status === 413) return 'book_edit.server.cover_too_large';
		}
		return 'book_edit.server.failed';
	}
	const KNOWN: Record<string, true> = Object.fromEntries(
		[
			'invalid_book',
			'invalid_isbn',
			'cover_invalid_image',
			'cover_invalid_url',
			'cover_blocked_address',
			'cover_download_failed',
			'cover_too_large',
			'cover_not_in_file',
			'invalid_chapters',
			'invalid_chapter_title',
			'invalid_chapter_start',
			'chapters_too_close',
			'invalid_merge',
			'invalid_split'
		].map((c) => [`book_edit.server.${c}`, true as const])
	);

	async function saveData(event?: SubmitEvent) {
		event?.preventDefault();
		error = validate(kind, form);
		if (error) return;
		busy = true;
		try {
			const result = await saveBook(kind, token, book.id, form, restore);
			form = { ...result.values };
			Object.assign(original, result.values);
			locked = result.locked_fields;
			restore = [];
			notice = 'book_edit.saved';
			changed = true;
		} catch (caught) {
			error = errorKey(caught);
		} finally {
			busy = false;
		}
	}

	function toggleRestore(field: string) {
		restore = restore.includes(field) ? restore.filter((f) => f !== field) : [...restore, field];
	}

	function onkey(event: KeyboardEvent) {
		if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 's') {
			event.preventDefault();
			if (tab === 'data') void saveData();
			else if (tab === 'chapters') void storeChapters();
		}
	}

	// --- cover ---
	// svelte-ignore state_referenced_locally
	let cover = $state<string | null>(coverUrl);
	// svelte-ignore state_referenced_locally
	let custom = $state(book.custom_cover === true);
	let link = $state('');
	let candidates = $state<(CoverCandidate & { preview?: string })[] | null>(null);
	const previews: string[] = [];

	async function coverDone(job: Promise<{ url: string; custom: boolean }>) {
		busy = true;
		error = null;
		try {
			const answer = await job;
			cover = answer.url;
			custom = answer.custom;
			notice = answer.custom ? 'book_edit.cover_saved' : 'book_edit.cover_reset_done';
			changed = true;
		} catch (caught) {
			error = errorKey(caught);
		} finally {
			busy = false;
		}
	}

	function onFile(event: Event & { currentTarget: HTMLInputElement }) {
		const file = event.currentTarget.files?.[0];
		event.currentTarget.value = '';
		if (!file) return;
		const problem = coverFileProblem(file);
		if (problem) return (error = problem);
		void coverDone(uploadCover(kind, token, book.id, file));
	}

	function onLink(event: SubmitEvent) {
		event.preventDefault();
		if (!/^https?:\/\//i.test(link.trim())) return (error = 'book_edit.errors.cover_link');
		void coverDone(coverFromLink(kind, token, book.id, link));
	}

	async function loadCandidates() {
		try {
			const list = await coverCandidates(kind, token, book.id);
			candidates = list.map((c) => ({ ...c }));
			for (const c of candidates) {
				candidatePicture(kind, token, book.id, c.key)
					.then((url) => {
						previews.push(url);
						c.preview = url;
					})
					.catch(() => (c.preview = ''));
			}
		} catch (caught) {
			candidates = [];
			error = errorKey(caught);
		}
	}

	$effect(() => {
		if (tab === 'cover' && candidates === null) void loadCandidates();
	});

	onDestroy(() => {
		for (const url of previews) URL.revokeObjectURL(url);
	});

	// --- chapters ---
	function addChapter() {
		const last = chapterRows.at(-1);
		chapterRows = [
			...chapterRows,
			{
				title: t('book_edit.chapter_new', { n: chapterRows.length + 1 }),
				start: last ? last.start : '0:00'
			}
		];
		chaptersDirty = true;
	}
	function removeChapter(i: number) {
		chapterRows = chapterRows.filter((_, n) => n !== i);
		chaptersDirty = true;
	}
	/** Merging with the previous one keeps the previous title and start. */
	function mergeUp(i: number) {
		if (i === 0) return;
		removeChapter(i);
	}
	function move(i: number, step: -1 | 1) {
		const j = i + step;
		if (j < 0 || j >= chapterRows.length) return;
		// Order follows the start times: swapping titles keeps the times in order.
		const rows = chapterRows.map((r) => ({ ...r }));
		[rows[i].title, rows[j].title] = [rows[j].title, rows[i].title];
		chapterRows = rows;
		chaptersDirty = true;
	}
	async function storeChapters() {
		const checked = chaptersFrom(chapterRows, duration);
		if (typeof checked === 'string') return (error = checked);
		busy = true;
		error = null;
		try {
			await saveChapters(token, book.id, checked);
			chapterRows = checked.map((c) => ({ title: c.title, start: formatClock(c.start_seconds) }));
			chaptersDirty = false;
			notice = 'book_edit.chapters_saved';
			changed = true;
		} catch (caught) {
			error = errorKey(caught);
		} finally {
			busy = false;
		}
	}
	async function chaptersFromFiles() {
		busy = true;
		try {
			await restoreChapters(token, book.id);
			chaptersDirty = false;
			notice = 'book_edit.chapters_restored';
			changed = true;
			onsaved();
		} catch (caught) {
			error = errorKey(caught);
		} finally {
			busy = false;
		}
	}

	// --- formats ---
	// svelte-ignore state_referenced_locally
	let defaultFile = $state<string | null>(book.default_file_id ?? null);
	let mergeWith = $state('');
	async function formatJob(job: () => Promise<unknown>, message: string) {
		busy = true;
		error = null;
		try {
			await job();
			notice = message;
			changed = true;
			onsaved();
		} catch (caught) {
			error = errorKey(caught);
		} finally {
			busy = false;
		}
	}

	function close() {
		if (changed) onsaved();
		onclose();
	}

	const field =
		'w-full rounded-md border border-neutral-700 bg-black px-2 py-1.5 text-sm text-neutral-100 focus:border-gold';
	const button =
		'rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim disabled:opacity-50';
	const LINK_PLACEHOLDER = 'https://';
	const LONG = new Set(['description']);
	const NUMBERS = new Set(['series_index', 'year']);
</script>

<svelte:window onkeydown={onkey} />

<Modal
	title={t(kind === 'audiobooks' ? 'book_edit.title_audiobook' : 'book_edit.title_ebook')}
	titleId="book-edit-title"
	size="xl"
	{dirty}
	{busy}
	onclose={close}
	onsubmit={tab === 'data' ? saveData : undefined}
>
	<ScrollTabs class="mb-4 gap-1 border-b border-white/10" current={tab}>
		{#each tabs as id (id)}
			<button
				type="button"
				class="rounded-t-md px-3 py-2 text-sm {tab === id
					? 'border-b-2 border-gold text-gold'
					: 'text-neutral-300 hover:text-neutral-100'}"
				aria-current={tab === id ? 'page' : undefined}
				onclick={() => (tab = id)}>{t(`book_edit.tab_${id}`)}</button
			>
		{/each}
	</ScrollTabs>

	{#if error}<p
			class="mb-3 rounded-md bg-red-950/60 px-3 py-2 text-sm text-red-300"
			role="alert"
			data-testid="book-edit-error"
		>
			{t(error)}
		</p>{/if}
	{#if notice && !error}<p
			class="mb-3 rounded-md bg-emerald-950/50 px-3 py-2 text-sm text-emerald-300"
			role="status"
		>
			{t(notice)}
		</p>{/if}

	{#if tab === 'data'}
		<p class="mb-3 text-xs text-neutral-500">{t('book_edit.lock_hint')}</p>
		<div class="grid gap-3 sm:grid-cols-2">
			{#each FIELDS[kind] as name (name)}
				<div
					class="flex flex-col gap-1 text-sm text-neutral-300 {LONG.has(name) || name === 'title'
						? 'sm:col-span-2'
						: ''}"
				>
					<div class="flex items-center gap-2">
						<label for={`book-${name}`}>{t(`book_edit.field.${name}`)}</label>
						{#if restore.includes(name)}
							<span class="rounded bg-sky-900/60 px-1.5 text-[11px] text-sky-200"
								>{t('book_edit.will_restore')}</span
							>
						{:else if locked.includes(name)}
							<span
								class="flex items-center gap-1 rounded bg-gold/15 px-1.5 text-[11px] text-gold"
								data-testid={`locked-${name}`}
								><Icon name="lock" class="size-3" />{t('book_edit.locked')}</span
							>
						{/if}
						{#if locked.includes(name)}
							<button
								type="button"
								class="ml-auto text-[11px] text-neutral-400 underline hover:text-gold"
								onclick={() => toggleRestore(name)}
								>{restore.includes(name)
									? t('book_edit.keep_mine')
									: t('book_edit.restore')}</button
							>
						{/if}
					</div>
					{#if LONG.has(name)}
						<textarea
							id={`book-${name}`}
							class={field}
							rows="5"
							maxlength="20000"
							bind:value={form[name]}
							disabled={restore.includes(name)}></textarea>
					{:else if NUMBERS.has(name)}
						<input
							id={`book-${name}`}
							class={field}
							type="number"
							step={name === 'year' ? '1' : '0.1'}
							min="0"
							bind:value={form[name]}
							disabled={restore.includes(name)}
						/>
					{:else}
						<input
							id={`book-${name}`}
							class={field}
							maxlength={name === 'language' ? 35 : name === 'isbn' ? 40 : 300}
							bind:value={form[name]}
							required={name === 'title'}
							disabled={restore.includes(name)}
						/>
					{/if}
				</div>
			{/each}
		</div>
	{:else if tab === 'cover'}
		<div class="flex flex-col gap-4 sm:flex-row">
			<div class="w-40 shrink-0">
				<div class="aspect-[2/3] overflow-hidden rounded-md bg-surface ring-1 ring-white/10">
					{#if cover}<img
							src={cover}
							alt={t('book_edit.cover_current')}
							class="size-full object-cover"
						/>{:else}<div class="grid size-full place-items-center text-xs text-neutral-500">
							{t('book_edit.no_cover')}
						</div>{/if}
				</div>
				<p class="mt-1 text-xs text-neutral-500">
					{custom ? t('book_edit.cover_custom') : t('book_edit.cover_auto')}
				</p>
				{#if custom}<button
						type="button"
						class="{button} mt-2 w-full"
						disabled={busy}
						onclick={() => coverDone(resetCover(kind, token, book.id))}
						>{t('book_edit.cover_reset')}</button
					>{/if}
			</div>
			<div class="flex min-w-0 flex-1 flex-col gap-4">
				<label class="flex flex-col gap-1 text-sm text-neutral-300">
					{t('book_edit.cover_upload')}
					<input
						type="file"
						accept="image/png,image/jpeg,image/webp"
						class="text-sm text-neutral-300"
						disabled={busy}
						onchange={onFile}
					/>
					<span class="text-xs text-neutral-500">{t('book_edit.cover_upload_hint')}</span>
				</label>
				<form class="flex flex-col gap-1 text-sm text-neutral-300" onsubmit={onLink}>
					<label for="cover-link">{t('book_edit.cover_link')}</label>
					<div class="flex gap-2">
						<input
							id="cover-link"
							class={field}
							type="url"
							placeholder={LINK_PLACEHOLDER}
							bind:value={link}
						/>
						<button type="submit" class={button} disabled={busy || !link.trim()}
							>{t('book_edit.cover_fetch')}</button
						>
					</div>
				</form>
				<div>
					<p class="mb-2 text-sm text-neutral-300">{t('book_edit.cover_from_book')}</p>
					{#if candidates === null}
						<p class="text-xs text-neutral-500">{t('common.loading')}</p>
					{:else if candidates.length === 0}
						<p class="text-xs text-neutral-500">{t('book_edit.no_candidates')}</p>
					{:else}
						<ul class="grid grid-cols-3 gap-2 sm:grid-cols-4">
							{#each candidates as c (c.key)}
								<li>
									<button
										type="button"
										class="block w-full overflow-hidden rounded-md text-left ring-1 ring-white/10 hover:ring-gold"
										disabled={busy}
										onclick={() => coverDone(pickCover(kind, token, book.id, c.key))}
										title={c.label}
									>
										<span class="block aspect-[2/3] bg-surface"
											>{#if c.preview}<img
													src={c.preview}
													alt=""
													class="size-full object-cover"
												/>{/if}</span
										>
										<span class="block truncate px-1 py-0.5 text-[11px] text-neutral-400"
											>{t(`book_edit.source_${c.source}`)} · {c.label}</span
										>
									</button>
								</li>
							{/each}
						</ul>
					{/if}
				</div>
			</div>
		</div>
	{:else if tab === 'chapters'}
		<p class="mb-3 text-xs text-neutral-500">{t('book_edit.chapters_hint')}</p>
		<ol class="flex flex-col gap-2">
			{#each chapterRows as row, i (i)}
				<li class="flex items-center gap-2">
					<span class="w-6 text-right text-xs text-neutral-500 tabular-nums">{i + 1}</span>
					<input
						class="{field} flex-1"
						aria-label={t('book_edit.chapter_title')}
						bind:value={row.title}
						oninput={() => (chaptersDirty = true)}
					/>
					<input
						class="{field} w-24 tabular-nums"
						aria-label={t('book_edit.chapter_start')}
						bind:value={row.start}
						oninput={() => (chaptersDirty = true)}
					/>
					<button
						type="button"
						class="text-neutral-400 hover:text-gold"
						aria-label={t('book_edit.move_up')}
						onclick={() => move(i, -1)}
						><Icon name="chevron_left" class="size-4 rotate-90" /></button
					>
					<button
						type="button"
						class="text-neutral-400 hover:text-gold"
						aria-label={t('book_edit.move_down')}
						onclick={() => move(i, 1)}
						><Icon name="chevron_right" class="size-4 rotate-90" /></button
					>
					<button
						type="button"
						class="text-xs text-neutral-400 hover:text-gold disabled:opacity-30"
						disabled={i === 0}
						onclick={() => mergeUp(i)}>{t('book_edit.merge_up')}</button
					>
					<button
						type="button"
						class="text-neutral-500 hover:text-red-400"
						aria-label={t('book_edit.chapter_delete')}
						onclick={() => removeChapter(i)}><Icon name="trash" class="size-4" /></button
					>
				</li>
			{/each}
		</ol>
		<div class="mt-3 flex flex-wrap gap-2">
			<button type="button" class={button} onclick={addChapter}>{t('book_edit.chapter_add')}</button
			>
			<button
				type="button"
				class="rounded-md bg-gold px-3 py-1.5 text-sm font-medium text-black disabled:opacity-50"
				disabled={busy || !chaptersDirty}
				onclick={storeChapters}>{t('book_edit.chapters_save')}</button
			>
			{#if book.chapters_locked}<button
					type="button"
					class={button}
					disabled={busy}
					onclick={chaptersFromFiles}>{t('book_edit.chapters_from_files')}</button
				>{/if}
		</div>
	{:else}
		<p class="mb-3 text-xs text-neutral-500">{t('book_edit.formats_hint')}</p>
		<ul class="flex flex-col gap-2">
			{#each files as f (f.id)}
				<li
					class="flex flex-wrap items-center gap-3 rounded-md border border-white/10 px-3 py-2 text-sm"
				>
					<label class="flex items-center gap-2">
						<input
							type="radio"
							name="default-file"
							value={f.id}
							checked={defaultFile === f.id}
							onchange={() =>
								formatJob(
									() => setDefaultFile(token, book.id, f.id).then(() => (defaultFile = f.id)),
									'book_edit.default_saved'
								)}
						/>
						<span class="rounded bg-white/10 px-2 py-0.5 text-xs font-semibold uppercase"
							>{f.format}</span
						>
					</label>
					<span class="min-w-0 flex-1 truncate text-neutral-300">{f.name}</span>
					<button
						type="button"
						class="text-xs text-neutral-400 hover:text-gold disabled:opacity-30"
						disabled={busy || files.length < 2}
						onclick={() => formatJob(() => splitFile(token, f.id), 'book_edit.split_done')}
						>{t('book_edit.split')}</button
					>
				</li>
			{/each}
		</ul>
		{#if defaultFile}<button
				type="button"
				class="{button} mt-2"
				disabled={busy}
				onclick={() =>
					formatJob(
						() => setDefaultFile(token, book.id, null).then(() => (defaultFile = null)),
						'book_edit.default_saved'
					)}>{t('book_edit.default_auto')}</button
			>{/if}
		<div class="mt-4 flex flex-wrap items-end gap-2">
			<label class="flex min-w-60 flex-1 flex-col gap-1 text-sm text-neutral-300">
				{t('book_edit.merge_label')}
				<select class={field} bind:value={mergeWith}>
					<option value="">{t('book_edit.merge_pick')}</option>
					{#each others as o (o.id)}<option value={o.id}
							>{o.title}{o.author ? ` – ${o.author}` : ''}</option
						>{/each}
				</select>
			</label>
			<button
				type="button"
				class={button}
				disabled={busy || !mergeWith}
				onclick={() =>
					formatJob(
						() => mergeBooks(token, book.id, [mergeWith]).then(() => (mergeWith = '')),
						'book_edit.merge_done'
					)}>{t('book_edit.merge')}</button
			>
		</div>
	{/if}

	{#snippet footer()}
		<div class="flex items-center justify-end gap-2">
			<button type="button" class={button} disabled={busy} onclick={close}
				>{t('book_edit.close')}</button
			>
			{#if tab === 'data'}<button
					type="submit"
					class="rounded-md bg-gold px-4 py-1.5 text-sm font-medium text-black disabled:opacity-50"
					disabled={busy}>{busy ? t('book_edit.saving') : t('book_edit.save')}</button
				>{/if}
		</div>
	{/snippet}
</Modal>
