<!--
  Faza 28 — FB2, HTML and TXT. The server already cleaned the HTML; here
  it is shown in a sandboxed frame without scripts (`sandbox` allows only
  same-origin reading of its scroll position) and with a policy that
  loads nothing from outside. Scrolled, or a screen at a time.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { buildAuthHeader } from '$lib/auth';
	import { THEMES } from '../api';
	import { excerpt, type ReaderProps, type SearchHit, type TocEntry } from './types';

	let { url, token, settings, start, onlocation, ontoc, onerror, text = false }: ReaderProps & { text?: boolean } = $props();

	let frame = $state<HTMLIFrameElement | null>(null);
	let body = $state<string | null>(null);

	function escape(s: string) {
		return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
	}

	const doc = $derived.by(() => {
		if (body === null) return '';
		const theme = THEMES[settings.theme];
		const font = settings.font === 'serif' ? 'Georgia, serif' : 'system-ui, sans-serif';
		return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'"><style>
			html,body{background:${theme.background};color:${theme.color};margin:0}
			body{max-width:42em;margin:0 auto;padding:1.5em;font-family:${font};font-size:${settings.fontSize}%;line-height:${settings.lineHeight}}
			img{max-width:100%;height:auto}a{color:inherit}pre{white-space:pre-wrap;font-family:inherit}
			blockquote{margin:1em 2em;font-style:italic}::selection{background:#cca04d55}
		</style></head><body>${body}</body></html>`;
	});

	function win(): Window | null {
		return frame?.contentWindow ?? null;
	}

	function report() {
		const w = win();
		const el = w?.document.scrollingElement;
		if (!w || !el) return;
		const max = Math.max(1, el.scrollHeight - el.clientHeight);
		const fraction = Math.min(1, el.scrollTop / max);
		onlocation({ locator: `pos:${fraction.toFixed(5)}`, fraction, label: `${Math.round(fraction * 100)}%` });
	}

	let pending: number | null = null;
	function onLoad() {
		const w = win();
		if (!w) return;
		const el = w.document.scrollingElement;
		const target = pending ?? (start?.startsWith('pos:') ? Number(start.slice(4)) : 0);
		pending = null;
		if (el && target > 0) el.scrollTop = target * (el.scrollHeight - el.clientHeight);
		w.addEventListener('scroll', report, { passive: true });
		w.addEventListener('keydown', (e) => window.dispatchEvent(new KeyboardEvent('keydown', { key: e.key })));
		const toc: TocEntry[] = [...w.document.querySelectorAll('h1, h2, h3')].slice(0, 500).map((h, i) => {
			h.setAttribute('data-toc', String(i));
			return { label: (h.textContent ?? '').trim().slice(0, 120) || `${i + 1}`, locator: `toc:${i}`, depth: Number(h.tagName[1]) - 1 };
		});
		ontoc(toc);
		report();
	}

	// A new theme or font rewrites the frame; keep the place.
	$effect(() => {
		void doc;
		const el = win()?.document.scrollingElement;
		if (el && el.scrollHeight > el.clientHeight) pending = el.scrollTop / (el.scrollHeight - el.clientHeight);
	});

	onMount(() => {
		fetch(url, { headers: buildAuthHeader(token) })
			.then(async (r) => {
				if (!r.ok) return onerror('load_failed');
				const content = await r.text();
				if (text) body = `<pre>${escape(content)}</pre>`;
				else {
					const parsed = new DOMParser().parseFromString(content, 'text/html');
					body = parsed.body.innerHTML;
				}
			})
			.catch(() => onerror('load_failed'));
	});

	function page(direction: 1 | -1) {
		const w = win();
		const el = w?.document.scrollingElement;
		if (el) el.scrollBy({ top: direction * (el.clientHeight - 40), behavior: settings.flow === 'scrolled' ? 'smooth' : 'auto' });
	}

	export function next() {
		page(1);
	}
	export function prev() {
		page(-1);
	}
	export function goTo(locator: string) {
		const w = win();
		if (!w) return;
		const el = w.document.scrollingElement;
		if (locator.startsWith('toc:')) w.document.querySelector(`[data-toc="${Number(locator.slice(4))}"]`)?.scrollIntoView();
		else if (locator.startsWith('pos:') && el) el.scrollTop = Number(locator.slice(4)) * (el.scrollHeight - el.clientHeight);
		else if (locator.startsWith('find:')) {
			const [, index, q] = locator.split(':');
			highlight(decodeURIComponent(q), Number(index));
		}
	}

	function textNodes(): Text[] {
		const w = win();
		if (!w) return [];
		const walker = w.document.createTreeWalker(w.document.body, NodeFilter.SHOW_TEXT);
		const out: Text[] = [];
		for (let n = walker.nextNode(); n; n = walker.nextNode()) out.push(n as Text);
		return out;
	}

	function highlight(query: string, nth: number) {
		const w = win();
		if (!w) return;
		const q = query.toLocaleLowerCase('pl');
		let seen = 0;
		for (const node of textNodes()) {
			const value = (node.textContent ?? '').toLocaleLowerCase('pl');
			for (let at = value.indexOf(q); at >= 0; at = value.indexOf(q, at + q.length)) {
				if (seen++ === nth) {
					const range = w.document.createRange();
					range.setStart(node, at);
					range.setEnd(node, at + q.length);
					const selection = w.getSelection();
					selection?.removeAllRanges();
					selection?.addRange(range);
					node.parentElement?.scrollIntoView({ block: 'center' });
					return;
				}
			}
		}
	}

	export async function search(query: string): Promise<SearchHit[]> {
		const q = query.trim();
		if (q.length < 2) return [];
		const lower = q.toLocaleLowerCase('pl');
		const hits: SearchHit[] = [];
		let n = 0;
		for (const node of textNodes()) {
			const value = node.textContent ?? '';
			const hay = value.toLocaleLowerCase('pl');
			for (let at = hay.indexOf(lower); at >= 0 && hits.length < 200; at = hay.indexOf(lower, at + lower.length)) {
				hits.push({ locator: `find:${n}:${encodeURIComponent(q)}`, excerpt: excerpt(value, at, q.length) });
				n++;
			}
		}
		return hits;
	}
</script>

{#if body !== null}
	<iframe bind:this={frame} title="" class="size-full border-0" sandbox="allow-same-origin" srcdoc={doc} onload={onLoad}></iframe>
{/if}
