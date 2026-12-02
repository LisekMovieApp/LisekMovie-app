<!--
  Faza 28 — PDF (and DJVU converted to PDF) through pdf.js (Apache-2.0):
  a page at a time or all pages scrolled (drawn as they come into view),
  fit to width or height, the outline as TOC, text search. The dark and
  sepia themes tint the page.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { buildAuthHeader } from '$lib/auth';
	import { BookLoadError, excerpt, fetchBook, type ReaderProps, type SearchHit, type TocEntry } from './types';

	let { url, token, settings, start, onlocation, ontoc, onerror }: ReaderProps = $props();

	type Page = { getViewport(o: { scale: number }): { width: number; height: number }; render(o: object): { promise: Promise<void> }; getTextContent(): Promise<{ items: { str?: string }[] }> };
	type Doc = { numPages: number; getPage(n: number): Promise<Page>; getOutline(): Promise<{ title: string; dest: unknown; items: unknown[] }[] | null>; getPageIndex(ref: unknown): Promise<number>; getDestination(name: string): Promise<unknown[] | null>; destroy(): Promise<void> };
	let doc: Doc | null = null;
	let pages = $state(0);
	let current = $state(1);
	let host: HTMLDivElement;
	let scroller: HTMLDivElement;
	let canvas = $state<HTMLCanvasElement | null>(null);
	// Bookkeeping only, never rendered.
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- not reactive state
	const drawn = new Set<number>();
	let observer: IntersectionObserver | null = null;
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- a cache, not reactive state
	const texts = new Map<number, string>();

	function report() {
		onlocation({ locator: `page:${current}`, fraction: pages > 1 ? (current - 1) / (pages - 1) : 1, label: `${current} / ${pages}` });
	}

	async function draw(n: number, target: HTMLCanvasElement) {
		if (!doc) return;
		const page = await doc.getPage(n);
		const base = page.getViewport({ scale: 1 });
		const width = scroller?.clientWidth || window.innerWidth;
		const height = scroller?.clientHeight || window.innerHeight;
		const fit = settings.flow === 'scrolled' || settings.fit === 'width' ? (width - 16) / base.width : Math.min((width - 16) / base.width, (height - 16) / base.height);
		const ratio = window.devicePixelRatio || 1;
		const viewport = page.getViewport({ scale: fit * ratio });
		target.width = viewport.width;
		target.height = viewport.height;
		target.style.width = `${viewport.width / ratio}px`;
		target.style.height = `${viewport.height / ratio}px`;
		const context = target.getContext('2d');
		if (context) await page.render({ canvasContext: context, viewport, canvas: target }).promise;
	}

	async function show() {
		if (settings.flow === 'scrolled') {
			drawn.clear();
			await tick();
			observer?.disconnect();
			observer = new IntersectionObserver(
				(entries) => {
					for (const e of entries) {
						const n = Number((e.target as HTMLElement).dataset.page);
						if (e.isIntersecting) {
							if (!drawn.has(n)) {
								drawn.add(n);
								void draw(n, e.target as HTMLCanvasElement);
							}
							if (e.intersectionRatio > 0.3 && n !== current) {
								current = n;
								report();
							}
						}
					}
				},
				{ root: scroller, threshold: [0, 0.3] }
			);
			for (const c of host.querySelectorAll('canvas[data-page]')) observer.observe(c);
			host.querySelector(`canvas[data-page="${current}"]`)?.scrollIntoView();
		} else if (canvas) {
			await draw(current, canvas);
		}
		report();
	}

	onMount(() => {
		let alive = true;
		(async () => {
			try {
				// Faza 31: our own fetch, then pdf.js reads the bytes. Handing
				// pdf.js the URL left the loading to its own range requests.
				const data = await fetchBook(url, buildAuthHeader(token), 'buffer');
				if (!alive) return;
				const pdfjs = await import('pdfjs-dist');
				const worker = (await import('pdfjs-dist/build/pdf.worker.min.mjs?url')).default;
				pdfjs.GlobalWorkerOptions.workerSrc = worker;
				const task = pdfjs.getDocument({ data: new Uint8Array(data), enableXfa: false });
				doc = (await task.promise) as unknown as Doc;
				if (!alive) return;
				pages = doc.numPages;
				const wanted = start?.startsWith('page:') ? Number(start.slice(5)) : 1;
				current = Math.min(Math.max(1, wanted || 1), pages);
				await tick();
				await show();
				const outline = (await doc.getOutline()) ?? [];
				const toc: TocEntry[] = [];
				const walk = async (items: { title: string; dest: unknown; items: unknown[] }[], depth: number) => {
					for (const item of items) {
						try {
							const dest = typeof item.dest === 'string' ? await doc!.getDestination(item.dest) : (item.dest as unknown[] | null);
							if (dest?.[0]) toc.push({ label: item.title, locator: `page:${(await doc!.getPageIndex(dest[0])) + 1}`, depth });
						} catch {
							/* an outline entry without a page */
						}
						if (item.items?.length) await walk(item.items as typeof items, depth + 1);
					}
				};
				await walk(outline, 0);
				ontoc(toc);
			} catch (error) {
				if (alive) onerror(error instanceof BookLoadError ? error.code : 'bad_book');
			}
		})();
		return () => {
			alive = false;
			observer?.disconnect();
			void doc?.destroy();
		};
	});

	let lastKey = '';
	$effect(() => {
		const key = `${settings.flow}|${settings.fit}`;
		if (doc && key !== lastKey) {
			lastKey = key;
			void tick().then(show);
		} else lastKey = key;
	});

	export function next() {
		if (current < pages) goTo(`page:${current + 1}`);
	}
	export function prev() {
		if (current > 1) goTo(`page:${current - 1}`);
	}
	export function goTo(locator: string) {
		const n = Number(locator.replace('page:', ''));
		if (!n || n < 1 || n > pages) return;
		current = n;
		if (settings.flow === 'scrolled') host.querySelector(`canvas[data-page="${n}"]`)?.scrollIntoView({ behavior: 'smooth' });
		else void show();
		report();
	}
	export async function search(query: string): Promise<SearchHit[]> {
		const q = query.trim().toLocaleLowerCase('pl');
		if (!doc || q.length < 2) return [];
		const hits: SearchHit[] = [];
		for (let n = 1; n <= pages && hits.length < 200; n++) {
			let text = texts.get(n);
			if (text === undefined) {
				const content = await (await doc.getPage(n)).getTextContent();
				text = content.items.map((i) => i.str ?? '').join(' ');
				texts.set(n, text);
			}
			const at = text.toLocaleLowerCase('pl').indexOf(q);
			if (at >= 0) hits.push({ locator: `page:${n}`, excerpt: `${n}: ${excerpt(text, at, q.length)}` });
		}
		return hits;
	}

	const tint = $derived(settings.theme === 'dark' ? 'invert(0.9) hue-rotate(180deg)' : settings.theme === 'sepia' ? 'sepia(0.5)' : 'none');
</script>

<div bind:this={scroller} class="size-full overflow-auto" style="background: {settings.theme === 'light' ? '#e5e5e5' : settings.theme === 'sepia' ? '#e8dcc0' : '#1a1a1a'}">
	<div bind:this={host} class="flex flex-col items-center gap-3 py-2" style="filter: {tint}">
		{#if settings.flow === 'scrolled'}
			{#each { length: pages } as _, i (i)}
				<canvas data-page={i + 1} class="bg-white shadow" style="width: 90%; height: 60vh"></canvas>
			{/each}
		{:else}
			<canvas bind:this={canvas} class="bg-white shadow"></canvas>
		{/if}
	</div>
</div>
