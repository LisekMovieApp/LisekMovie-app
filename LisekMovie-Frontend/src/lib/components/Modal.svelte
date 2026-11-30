<!--
  Faza 29 — the one dialog shell of the app. It never grows past the
  viewport (`100dvh`, so mobile browser bars count): the header stays on
  top, the body scrolls on its own (`overscroll-behavior: contain`) and the
  footer with the buttons is always visible. While open the page behind
  does not scroll, Tab stays inside the dialog, and focus returns where it
  was afterwards. Esc and a click on the backdrop close it, except when the
  form has unsaved changes (`dirty`): then the footer asks first.

  With `onsubmit` the body and the footer are one `<form>`, so a submit
  button in the footer submits the fields in the body.
-->
<script module lang="ts">
	let open = 0;
	let saved = '';

	/** Locks the page scroll while at least one dialog is open. */
	export function lockScroll(): () => void {
		if (open++ === 0) {
			saved = document.body.style.overflow;
			document.body.style.overflow = 'hidden';
		}
		return () => {
			if (--open === 0) document.body.style.overflow = saved;
		};
	}

	const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
</script>

<script lang="ts">
	import type { Snippet } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from './Icon.svelte';

	let {
		title,
		titleId = `dialog-${Math.random().toString(36).slice(2, 9)}`,
		size = 'md',
		dirty = false,
		busy = false,
		onclose,
		onsubmit,
		children,
		footer,
		headerExtra,
		bodyClass = ''
	}: {
		title: string;
		titleId?: string;
		/** sm ≈ 24rem, md ≈ 32rem, lg ≈ 42rem, xl = min(92vw, 56rem). */
		size?: 'sm' | 'md' | 'lg' | 'xl';
		/** Unsaved changes: Esc and the backdrop ask before closing. */
		dirty?: boolean;
		/** Saving: closing is not offered. */
		busy?: boolean;
		onclose: () => void;
		onsubmit?: (event: SubmitEvent) => void;
		children: Snippet;
		footer?: Snippet;
		headerExtra?: Snippet;
		bodyClass?: string;
	} = $props();

	let panel = $state<HTMLElement>();
	let confirming = $state(false);

	const width = $derived(
		{ sm: 'max-w-sm', md: 'max-w-lg', lg: 'max-w-2xl', xl: 'max-w-[min(92vw,56rem)]' }[size]
	);

	/** Esc, the backdrop, the × button. */
	function requestClose() {
		if (busy) return;
		if (dirty) confirming = true;
		else onclose();
	}

	$effect(() => {
		const unlock = lockScroll();
		const before = document.activeElement as HTMLElement | null;
		// The first field (or button) gets the focus.
		const first = panel?.querySelector<HTMLElement>('[autofocus], input:not([type="hidden"]), select, textarea') ?? panel?.querySelector<HTMLElement>(FOCUSABLE);
		first?.focus();
		return () => {
			unlock();
			before?.focus?.();
		};
	});

	function onkeydown(event: KeyboardEvent) {
		if (event.key === 'Escape') {
			event.stopPropagation();
			if (confirming) confirming = false;
			else requestClose();
			return;
		}
		if (event.key !== 'Tab' || !panel) return;
		const items = [...panel.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.offsetParent !== null || el === document.activeElement);
		if (items.length === 0) return;
		const first = items[0];
		const last = items[items.length - 1];
		if (event.shiftKey && document.activeElement === first) {
			event.preventDefault();
			last.focus();
		} else if (!event.shiftKey && document.activeElement === last) {
			event.preventDefault();
			first.focus();
		}
	}
</script>

{#snippet inner()}
	<div class="min-h-0 flex-1 overflow-y-auto overscroll-contain px-5 py-4 md:px-6 {bodyClass}" data-testid="modal-body">
		{@render children()}
	</div>
	<div class="shrink-0 border-t border-white/10 px-5 py-3 md:px-6" data-testid="modal-footer">
		{#if confirming}
			<div class="flex flex-wrap items-center justify-end gap-2" role="alert">
				<span class="mr-auto text-sm text-neutral-300">{t('dialog.discard_question')}</span>
				<button type="button" class="rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim" onclick={() => (confirming = false)}>{t('dialog.keep_editing')}</button>
				<button type="button" class="rounded-md bg-red-600 px-3 py-1.5 text-sm text-white hover:bg-red-500" onclick={onclose}>{t('dialog.discard')}</button>
			</div>
		{:else if footer}
			{@render footer()}
		{/if}
	</div>
{/snippet}

<div
	role="presentation"
	class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-[max(0.75rem,env(safe-area-inset-top))_max(0.75rem,env(safe-area-inset-right))_max(0.75rem,env(safe-area-inset-bottom))_max(0.75rem,env(safe-area-inset-left))] sm:p-4"
	onclick={(e) => e.target === e.currentTarget && requestClose()}
>
	<div
		bind:this={panel}
		role="dialog"
		aria-modal="true"
		aria-labelledby={titleId}
		tabindex="-1"
		{onkeydown}
		class="flex max-h-[calc(100dvh-1.5rem)] w-full {width} flex-col rounded-xl border border-white/10 bg-surface text-neutral-100 shadow-2xl outline-none sm:max-h-[calc(100dvh-2rem)]"
	>
		<div class="flex shrink-0 items-center justify-between gap-3 border-b border-white/10 px-5 py-3 md:px-6">
			<h2 id={titleId} class="min-w-0 truncate text-lg font-semibold text-neutral-100">{title}</h2>
			<div class="flex shrink-0 items-center gap-2">
				{#if headerExtra}{@render headerExtra()}{/if}
				<button type="button" class="grid size-8 place-items-center rounded-full text-neutral-400 hover:bg-white/10 hover:text-gold disabled:opacity-40" aria-label={t('dialog.close')} disabled={busy} onclick={requestClose}>
					<Icon name="close" class="size-5" />
				</button>
			</div>
		</div>
		{#if onsubmit}
			<form class="flex min-h-0 flex-1 flex-col" {onsubmit}>{@render inner()}</form>
		{:else}
			{@render inner()}
		{/if}
	</div>
</div>
