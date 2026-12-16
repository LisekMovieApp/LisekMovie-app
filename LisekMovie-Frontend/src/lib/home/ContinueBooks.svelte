<!--
  Faza 28 — the home page's "Kontynuuj słuchanie" and "Kontynuuj czytanie"
  rows: audiobooks and e-books the account is in the middle of. A row only
  appears when it has something; errors keep it hidden.
-->
<script lang="ts">
	import { sized } from '$lib/media/api';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { bookCover, fetchContinueListening, type Book } from '$lib/audiobooks/api';
	import { ebookCover, fetchContinueReading, type Ebook } from '$lib/ebooks/api';

	let { token, listen = true, read = true }: { token: string; listen?: boolean; read?: boolean } = $props();

	let books = $state<Book[]>([]);
	let ebooks = $state<Ebook[]>([]);
	let broken = $state<Record<string, boolean>>({});

	$effect(() => {
		if (!token) return;
		if (listen) fetchContinueListening(token).then((r) => (books = r)).catch(() => (books = []));
		if (read) fetchContinueReading(token).then((r) => (ebooks = r)).catch(() => (ebooks = []));
	});

	const listened = (b: Book) => (b.duration_seconds > 0 ? Math.min(1, (b.position_seconds ?? 0) / b.duration_seconds) : 0);
</script>

{#if books.length > 0}
	<section class="px-4 md:px-12" aria-label={t('home.row_continue_listening')}>
		<h2 class="mb-3 text-lg font-semibold text-neutral-100 md:text-xl">{t('home.row_continue_listening')}</h2>
		<ul class="flex gap-3 overflow-x-auto pb-2">
			{#each books as book (book.id)}
				<li class="w-36 shrink-0">
					<a href={resolve('/audiobook/[id]', { id: book.id })} class="group block">
						<div class="relative aspect-square overflow-hidden rounded-lg bg-surface">
							{#if book.has_cover && !broken[book.id]}
								<img {...sized(bookCover(book.id, token), 152)} alt="" loading="lazy" class="size-full object-cover" onerror={() => (broken[book.id] = true)} />
							{:else}
								<div class="grid size-full place-items-center text-neutral-600"><Icon name="headphones" class="size-8" /></div>
							{/if}
							<div class="absolute inset-x-0 bottom-0 h-1 bg-black/50"><div class="h-full bg-gold" style="width: {listened(book) * 100}%"></div></div>
						</div>
						<p class="mt-2 truncate text-sm text-neutral-100 group-hover:text-gold">{book.title}</p>
						<p class="truncate text-xs text-neutral-400">{book.author ?? ''}</p>
					</a>
				</li>
			{/each}
		</ul>
	</section>
{/if}

{#if ebooks.length > 0}
	<section class="px-4 md:px-12" aria-label={t('home.row_continue_reading')}>
		<h2 class="mb-3 text-lg font-semibold text-neutral-100 md:text-xl">{t('home.row_continue_reading')}</h2>
		<ul class="flex gap-3 overflow-x-auto pb-2">
			{#each ebooks as book (book.id)}
				<li class="w-32 shrink-0">
					<a href={resolve('/ebook/[id]', { id: book.id })} class="group block">
						<div class="relative aspect-[2/3] overflow-hidden rounded-lg bg-surface">
							{#if book.has_cover && !broken[book.id]}
								<img {...sized(ebookCover(book.id, token), 152)} alt="" loading="lazy" class="size-full object-cover" onerror={() => (broken[book.id] = true)} />
							{:else}
								<div class="grid size-full place-items-center p-2 text-center text-xs text-neutral-400">{book.title}</div>
							{/if}
							<div class="absolute inset-x-0 bottom-0 h-1 bg-black/50"><div class="h-full bg-gold" style="width: {(book.fraction ?? 0) * 100}%"></div></div>
						</div>
						<p class="mt-2 truncate text-sm text-neutral-100 group-hover:text-gold">{book.title}</p>
						<p class="truncate text-xs text-neutral-400">{book.author ?? ''}</p>
					</a>
				</li>
			{/each}
		</ul>
	</section>
{/if}
