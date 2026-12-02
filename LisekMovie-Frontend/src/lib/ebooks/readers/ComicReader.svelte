<!--
  Faza 28 — comics and manga (CBZ, CBR): one page at a time or all pages
  scrolled, fit to width or height, right-to-left for manga (from
  ComicInfo or the reader's setting). The next page is loaded ahead.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { comicStep, fetchComic, pageUrl } from '../api';
	import type { ReaderProps, SearchHit } from './types';

	let { url, token, settings, start, onlocation, ontoc, onerror }: ReaderProps = $props();

	// `url` is /api/ebooks/files/{id}/content; the pages come from /page/{n}.
	const fileId = $derived(url.split('/files/')[1]?.split('/')[0] ?? '');
	let pages = $state(0);
	let page = $state(0);
	let bookRtl = $state(false);
	const rtl = $derived(settings.rtl ?? bookRtl);
	// Faza 31: a page that did not load says so and can be asked again
	// (the retry number makes a fresh URL); the next page is loaded ahead
	// with an Image(), the same in every browser.
	let broken = $state<Record<number, boolean>>({});
	let retry = $state(0);
	function src(i: number): string {
		const base = pageUrl(fileId, i, token);
		return retry ? `${base}${base.includes('?') ? '&' : '?'}r=${retry}` : base;
	}
	function again() {
		broken = {};
		retry += 1;
	}
	$effect(() => {
		if (pages > 0 && page + 1 < pages) new Image().src = src(page + 1);
	});

	function report() {
		onlocation({ locator: `page:${page + 1}`, fraction: pages > 1 ? page / (pages - 1) : 1, label: `${page + 1} / ${pages}` });
	}

	onMount(() => {
		fetchComic(token, fileId)
			.then((info) => {
				pages = info.pages;
				bookRtl = info.right_to_left;
				const wanted = start?.startsWith('page:') ? Number(start.slice(5)) - 1 : 0;
				page = Math.min(Math.max(0, wanted || 0), Math.max(0, pages - 1));
				ontoc([]);
				if (pages === 0) onerror('no_pages');
				else report();
			})
			.catch(() => onerror('load_failed'));
	});

	export function next() {
		page = Math.min(pages - 1, page + 1);
		report();
	}
	export function prev() {
		page = Math.max(0, page - 1);
		report();
	}
	export function goTo(locator: string) {
		const n = Number(locator.replace('page:', '')) - 1;
		if (n >= 0 && n < pages) {
			page = n;
			report();
			if (settings.flow === 'scrolled') document.getElementById(`comic-${n}`)?.scrollIntoView();
		}
	}
	export async function search(): Promise<SearchHit[]> {
		return [];
	}

	/** A click on the left or right half turns the page (mirrored in RTL). */
	function click(event: MouseEvent) {
		const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
		const side = event.clientX - box.left < box.width / 2 ? 'left' : 'right';
		page = comicStep(page, pages, side, rtl);
		report();
	}

	const fit = $derived(settings.fit === 'width' ? 'w-full h-auto' : 'max-h-full w-auto');
</script>

{#if settings.flow === 'scrolled'}
	<div class="size-full overflow-auto bg-black" dir={rtl ? 'rtl' : 'ltr'}>
		{#each { length: pages } as _, i (i)}
			{#if broken[i]}
				<p id={`comic-${i}`} class="mx-auto my-6 text-center text-sm text-red-300" role="alert">{t('ebooks.errors.page_failed', { n: i + 1 })} <button type="button" class="ml-2 text-gold underline" onclick={again}>{t('ebooks.retry')}</button></p>
			{:else}
				<img id={`comic-${i}`} src={src(i)} alt={t('ebooks.page_n', { n: i + 1 })} loading="lazy" class="mx-auto block {settings.fit === 'width' ? 'w-full' : 'max-h-screen'}" onerror={() => (broken[i] = true)} />
			{/if}
		{/each}
	</div>
{:else if pages > 0}
	{#if broken[page]}
		<div class="grid size-full place-items-center bg-black p-6 text-center">
			<p class="text-sm text-red-300" role="alert">{t('ebooks.errors.page_failed', { n: page + 1 })}</p>
			<button type="button" class="mt-3 rounded-md bg-gold px-4 py-2 text-sm text-black" onclick={again}>{t('ebooks.retry')}</button>
		</div>
	{:else}
		<button type="button" class="grid size-full place-items-center overflow-auto bg-black" onclick={click} aria-label={t('ebooks.turn_page')}>
			<img src={src(page)} alt={t('ebooks.page_n', { n: page + 1 })} class="{fit} object-contain" onerror={() => (broken[page] = true)} />
		</button>
	{/if}
{/if}
