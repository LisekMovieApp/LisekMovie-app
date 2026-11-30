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
			<img id={`comic-${i}`} src={pageUrl(fileId, i, token)} alt={t('ebooks.page_n', { n: i + 1 })} loading="lazy" class="mx-auto block {settings.fit === 'width' ? 'w-full' : 'max-h-screen'}" />
		{/each}
	</div>
{:else if pages > 0}
	<button type="button" class="grid size-full place-items-center overflow-auto bg-black" onclick={click} aria-label={t('ebooks.turn_page')}>
		<img src={pageUrl(fileId, page, token)} alt={t('ebooks.page_n', { n: page + 1 })} class="{fit} object-contain" />
	</button>
	{#if page + 1 < pages}<link rel="prefetch" href={pageUrl(fileId, page + 1, token)} />{/if}
{/if}
