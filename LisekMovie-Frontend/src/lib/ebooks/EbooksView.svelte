<!--
  Faza 28 — an e-book library: covers, grouping by author or series,
  filters (in progress, unread, read), sorting and search.
-->
<script lang="ts">
	import { sized } from '$lib/media/api';
	import ListError from '$lib/components/ListError.svelte';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import LibraryTitle from '$lib/libraries/LibraryTitle.svelte';
	import { groupBy } from '$lib/audiobooks/api';
	import { EBOOK_FILTERS, EBOOK_SORTS, ebookCover, fetchEbooks, type Ebook, type EbookFilter, type EbookSort } from './api';

	let { libraryId, name, subtitle = null, token }: { libraryId: string; name: string; subtitle?: string | null; token: string } = $props();

	let books = $state<Ebook[] | null>(null);
	let failed = $state<unknown>(null);
	let attempt = $state(0);
	let filter = $state<EbookFilter>('all');
	let sort = $state<EbookSort>('title');
	let group = $state<'none' | 'author' | 'series'>('none');
	let q = $state('');
	let search = $state('');
	let broken = $state<Record<string, boolean>>({});
	let timer: ReturnType<typeof setTimeout> | undefined;

	$effect(() => {
		const [id, f, s, text] = [libraryId, filter, sort, search];
		void attempt;
		let alive = true;
		failed = null;
		fetchEbooks(token, id, f, s, text)
			.then((r) => alive && (books = r))
			.catch((error) => alive && (failed = error ?? true));
		return () => {
			alive = false;
		};
	});

	const groups = $derived(books === null ? [] : group === 'none' ? [{ name: null, books }] : groupBy(books, group));
	const progress = (b: Ebook) => (b.finished ? 1 : (b.fraction ?? 0));
	const field = 'rounded-md border border-neutral-700 bg-black px-2 py-1.5 text-sm text-neutral-100 focus:border-gold';
</script>

<div class="mx-auto max-w-6xl px-4 md:px-8">
	<LibraryTitle {name} {subtitle} />

	<div class="mt-4 flex flex-wrap items-center gap-3">
		<div class="flex flex-wrap gap-2" role="group" aria-label={t('ebooks.filter')}>
			{#each EBOOK_FILTERS as f (f)}
				<button type="button" aria-pressed={filter === f} class="rounded-full px-3 py-1 text-sm {filter === f ? 'bg-gold text-black' : 'bg-white/5 text-neutral-300 hover:bg-white/10'}" onclick={() => (filter = f)}>{t(`ebooks.filters.${f}`)}</button>
			{/each}
		</div>
		<input
			type="search"
			class="{field} w-56 max-w-full"
			placeholder={t('ebooks.search')}
			aria-label={t('ebooks.search')}
			bind:value={q}
			oninput={() => {
				clearTimeout(timer);
				timer = setTimeout(() => (search = q), 250);
			}}
		/>
		<label class="flex items-center gap-2 text-sm text-neutral-400">
			{t('ebooks.sort')}
			<select class={field} bind:value={sort}>{#each EBOOK_SORTS as s (s)}<option value={s}>{t(`ebooks.sorts.${s}`)}</option>{/each}</select>
		</label>
		<label class="flex items-center gap-2 text-sm text-neutral-400">
			{t('ebooks.group')}
			<select class={field} bind:value={group}>
				<option value="none">{t('ebooks.group_none')}</option>
				<option value="author">{t('ebooks.group_author')}</option>
				<option value="series">{t('ebooks.group_series')}</option>
			</select>
		</label>
	</div>

	<div class="mt-6">
		{#if failed}
			<ListError error={failed} message={t('ebooks.load_failed')} onretry={() => attempt++} />
		{:else if books === null}
			<div class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6" aria-busy="true">
				{#each { length: 12 } as _, i (i)}<div class="aspect-[2/3] animate-pulse rounded-lg bg-surface"></div>{/each}
			</div>
		{:else if books.length === 0}
			<p class="text-sm text-neutral-500">{filter === 'all' && !search ? t('ebooks.empty_library') : t('ebooks.no_results')}</p>
		{:else}
			{#each groups as g (g.name ?? '')}
				{#if group !== 'none'}<h2 class="mt-6 mb-3 text-lg font-semibold text-neutral-100">{g.name ?? (group === 'author' ? t('ebooks.no_author') : t('ebooks.no_series'))}</h2>{/if}
				<ul class="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6">
					{#each g.books as book (book.id)}
						<li>
							<a href={resolve('/ebook/[id]', { id: book.id })} class="group block">
								<div class="relative aspect-[2/3] overflow-hidden rounded-lg bg-surface">
									{#if book.has_cover && !broken[book.id]}
										<img {...sized(ebookCover(book.id, token), 200, '(min-width: 1024px) 200px, 40vw')} alt="" loading="lazy" class="size-full object-cover transition-transform group-hover:scale-105" onerror={() => (broken[book.id] = true)} />
									{:else}
										<div class="grid size-full place-items-center p-3 text-center text-sm text-neutral-400"><Icon name="book" class="mb-2 size-8 text-neutral-600" />{book.title}</div>
									{/if}
									{#if book.finished}
										<span class="absolute top-2 right-2 rounded bg-black/70 px-1.5 py-0.5 text-xs text-gold">{t('ebooks.heard')}</span>
									{/if}
									{#if progress(book) > 0 && !book.finished}
										<div class="absolute inset-x-0 bottom-0 h-1 bg-black/50"><div class="h-full bg-gold" style="width: {progress(book) * 100}%"></div></div>
									{/if}
								</div>
								<p class="mt-2 truncate text-sm font-medium text-neutral-100 group-hover:text-gold">{book.title}</p>
								<p class="mt-0.5 flex flex-wrap gap-1">{#each book.formats as f (f)}<span class="rounded bg-white/5 px-1 text-[10px] text-neutral-400 uppercase">{f}</span>{/each}</p>
								<p class="truncate text-xs text-neutral-400">{book.author ?? ''}{book.series ? ` · ${book.series}${book.series_index !== null && book.series_index !== undefined ? ` #${book.series_index}` : ''}` : ''}</p>
							</a>
						</li>
					{/each}
				</ul>
			{/each}
		{/if}
	</div>
</div>
