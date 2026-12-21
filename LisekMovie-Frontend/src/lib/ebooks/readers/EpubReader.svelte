<!--
  Faza 28 — EPUB through epub.js (BSD-2-Clause). The book's pages render
  in epub.js's own iframes without scripts (`allowScriptedContent` off).
  Paginated or scrolled, theme, font, size and line height, the TOC,
  search across chapters and highlights.
-->
<script lang="ts">
	import { safeDispose } from '$lib/util/dispose';
	import { mapUnloadToPagehide } from './unloadShim';
	import { onMount } from 'svelte';
	import { buildAuthHeader } from '$lib/auth';
	import { loadModule } from '$lib/app/staleClient';
	import { THEMES } from '../api';
	import { BookLoadError, excerpt, fetchBook, type ReaderProps, type SearchHit } from './types';

	let { url, token, settings, start, onlocation, ontoc, onerror, onselect, highlights = [] }: ReaderProps = $props();

	let host: HTMLDivElement;
	// epub.js has loose types; the few calls used here are typed by hand.
	type Rendition = {
		display(target?: string): Promise<void>;
		next(): Promise<void>;
		prev(): Promise<void>;
		on(event: string, cb: (...args: never[]) => void): void;
		themes: { register(name: string, styles: object): void; select(name: string): void; fontSize(size: string): void; override(name: string, value: string): void };
		annotations: { highlight(cfi: string, data?: object, cb?: () => void, className?: string, styles?: object): void; remove(cfi: string, type: string): void };
		flow(flow: string): void;
		destroy(): void;
		getRange(cfi: string): Range | null;
	};
	type Book = {
		ready: Promise<void>;
		loaded: { navigation: Promise<{ toc: { label: string; href: string; subitems?: unknown[] }[] }> };
		locations: { generate(chars: number): Promise<unknown>; percentageFromCfi(cfi: string): number; length(): number };
		spine: { get?(target: string): unknown; spineItems: { load(r: unknown): Promise<unknown>; find(q: string): { cfi: string; excerpt: string }[]; unload(): void }[] };
		load: unknown;
		renderTo(el: HTMLElement, options: object): Rendition;
		destroy(): void;
	};
	let book: Book | null = null;
	let rendition: Rendition | null = null;
	let shown: string[] = [];
	let locationsReady = false;

	function applySettings() {
		if (!rendition) return;
		const theme = THEMES[settings.theme];
		rendition.themes.register('lisek', {
			body: { background: `${theme.background} !important`, color: `${theme.color} !important`, 'line-height': `${settings.lineHeight} !important`, 'font-family': settings.font === 'serif' ? 'Georgia, serif !important' : 'system-ui, sans-serif !important' },
			'p, li, span, div': { 'line-height': `${settings.lineHeight} !important` },
			a: { color: `${theme.color} !important` }
		});
		rendition.themes.select('lisek');
		rendition.themes.fontSize(`${settings.fontSize}%`);
	}

	/**
	 * Faza 33: opens the saved position, or the beginning when that position
	 * is not in this book (another edition after a rescan, an old CFI) or
	 * cannot be shown in time. epub.js answers an unknown CFI with an error
	 * thrown outside the promise ("e.equals is not a function") and a
	 * `display()` that never settles: the reader stayed empty.
	 */
	async function showStart(view: Rendition, opened: Book, saved: string | null) {
		await opened.ready;
		const usable = saved && saved.startsWith('epubcfi') && safeSpineHas(opened, saved) ? saved : undefined;
		if (usable) {
			const shown = await Promise.race([
				view.display(usable).then(
					() => true,
					() => false
				),
				new Promise<boolean>((resolve) => setTimeout(() => resolve(false), 8000))
			]);
			if (shown) return;
		}
		await view.display();
	}

	function safeSpineHas(opened: Book, cfi: string): boolean {
		try {
			return Boolean(opened.spine.get?.(cfi));
		} catch {
			return false;
		}
	}

	onMount(() => {
		let alive = true;
		(async () => {
			try {
				const data = await fetchBook(url, buildAuthHeader(token), 'buffer');
				const { default: ePub } = await loadModule(() => import('epubjs'));
				if (!alive) return;
				mapUnloadToPagehide();
				book = (ePub as unknown as (data: ArrayBuffer) => Book)(data);
				rendition = book.renderTo(host, { width: '100%', height: '100%', flow: settings.flow === 'scrolled' ? 'scrolled-doc' : 'paginated', spread: 'none', allowScriptedContent: false });
				applySettings();
				rendition.on('relocated', (location: { start: { cfi: string; percentage: number; displayed: { page: number; total: number } } }) => {
					const cfi = location.start.cfi;
					const fraction = locationsReady && book ? book.locations.percentageFromCfi(cfi) : location.start.percentage;
					onlocation({ locator: cfi, fraction: fraction || 0, label: `${Math.round((fraction || 0) * 100)}%` });
				});
				rendition.on('selected', (cfiRange: string, contents: { window: Window }) => {
					const quote = contents.window.getSelection()?.toString().trim() ?? '';
					onselect?.(quote ? { locator: cfiRange, quote: quote.slice(0, 4000) } : null);
				});
				await showStart(rendition, book, start);
				if (!alive) return;
				const nav = await book.loaded.navigation;
				const flat: { label: string; locator: string; depth: number }[] = [];
				const walk = (items: { label: string; href: string; subitems?: unknown[] }[], depth: number) => {
					for (const item of items) {
						flat.push({ label: item.label.trim(), locator: item.href, depth });
						if (item.subitems?.length) walk(item.subitems as typeof items, depth + 1);
					}
				};
				walk(nav.toc, 0);
				ontoc(flat);
				// Percentages across the whole book (in the background).
				book.locations.generate(1600).then(() => (locationsReady = true)).catch(() => undefined);
			} catch (error) {
				if (alive) onerror(error instanceof BookLoadError ? error.code : 'bad_book');
			}
		})();
		// Faza 32: epub.js can throw from destroy() on a book that is still
		// opening; the teardown must not (it would stop the navigation).
		return () => {
			alive = false;
			safeDispose(rendition, 'destroy');
			safeDispose(book, 'destroy');
			rendition = null;
			book = null;
		};
	});

	$effect(() => {
		void settings.theme;
		void settings.fontSize;
		void settings.lineHeight;
		void settings.font;
		applySettings();
	});

	let lastFlow: string | null = null;
	$effect(() => {
		const flow = settings.flow;
		if (lastFlow === null) lastFlow = flow;
		if (rendition && flow !== lastFlow) {
			lastFlow = settings.flow;
			rendition.flow(settings.flow === 'scrolled' ? 'scrolled-doc' : 'paginated');
		}
	});

	$effect(() => {
		if (!rendition) return;
		const wanted = highlights.map((h) => h.locator);
		for (const cfi of shown) if (!wanted.includes(cfi)) rendition.annotations.remove(cfi, 'highlight');
		for (const h of highlights) {
			if (!shown.includes(h.locator)) {
				const fill = { yellow: '#facc15', green: '#4ade80', blue: '#60a5fa', pink: '#f472b6' }[h.color ?? 'yellow'] ?? '#facc15';
				rendition.annotations.highlight(h.locator, {}, () => undefined, 'lisek-hl', { fill, 'fill-opacity': '0.35' });
			}
		}
		shown = wanted;
	});

	export function next() {
		void rendition?.next();
	}
	export function prev() {
		void rendition?.prev();
	}
	export function goTo(locator: string) {
		void rendition?.display(locator);
	}
	export async function search(query: string): Promise<SearchHit[]> {
		if (!book || query.trim().length < 2) return [];
		const hits: SearchHit[] = [];
		for (const item of book.spine.spineItems) {
			try {
				await item.load(book.load);
				for (const found of item.find(query.trim())) {
					hits.push({ locator: found.cfi, excerpt: excerpt(found.excerpt, 0, 0) });
					if (hits.length >= 200) break;
				}
				item.unload();
			} catch {
				/* skip a chapter that fails */
			}
			if (hits.length >= 200) break;
		}
		return hits;
	}
</script>

<div bind:this={host} class="size-full" style="background: {THEMES[settings.theme].background}"></div>
