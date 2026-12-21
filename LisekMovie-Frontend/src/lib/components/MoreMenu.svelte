<!--
  The "⋮" button of a detail page (Faza 9): a small menu for the less
  frequent actions (download, edit metadata, fix match). While open it is
  its own spatial-navigation scope (the remote stays inside it, the first
  entry takes focus); Escape, Back or a click outside closes it and gives
  focus back to the button.

  Faza 46: entries may have an icon and a "danger" look (Usuń); the keys
  of a menu (↓ ↑ Home End, Enter/Space, Esc); the panel grows out of the
  button like the account menu (Faza 36: transform and opacity only, a
  short fade with reduced motion); on phones it is a sheet from the bottom.
  With no entries there is no button at all.
-->
<script module lang="ts">
	import type { IconName } from './Icon.svelte';

	export interface MoreEntry {
		labelKey: string;
		onselect: () => void;
		disabled?: boolean;
		icon?: IconName;
		danger?: boolean;
		/** A stable id (tests, analytics); defaults to the label key. */
		id?: string;
	}
</script>

<script lang="ts">
	import { tick } from 'svelte';
	import { t } from '$lib/i18n';
	import { navScope } from '$lib/spatial/spatial';
	import Icon from './Icon.svelte';

	interface Props {
		entries: MoreEntry[];
		/** Smaller round button on a dark chip (cards, list rows). */
		compact?: boolean;
	}

	let { entries, compact = false }: Props = $props();
	let open = $state(false);
	let trigger: HTMLButtonElement | undefined = $state();
	let panel: HTMLDivElement | undefined = $state();

	const items = () => (panel ? Array.from(panel.querySelectorAll<HTMLElement>('[role="menuitem"]:not([disabled])')) : []);

	function close(refocus = true) {
		open = false;
		if (refocus) trigger?.focus({ preventScroll: true });
	}

	async function openMenu(focus: 'first' | 'last' | 'none') {
		open = true;
		await tick();
		if (focus === 'first') items()[0]?.focus();
		else if (focus === 'last') items().at(-1)?.focus();
	}

	function choose(entry: MoreEntry) {
		close();
		entry.onselect();
	}

	function onTriggerKey(event: KeyboardEvent) {
		if (event.key === 'ArrowDown') {
			event.preventDefault();
			void openMenu('first');
		} else if (event.key === 'ArrowUp') {
			event.preventDefault();
			void openMenu('last');
		}
	}

	function onMenuKey(event: KeyboardEvent) {
		const list = items();
		const index = list.indexOf(document.activeElement as HTMLElement);
		let next: HTMLElement | undefined;
		if (event.key === 'ArrowDown') next = list[(index + 1) % list.length];
		else if (event.key === 'ArrowUp') next = list[(index - 1 + list.length) % list.length];
		else if (event.key === 'Home') next = list[0];
		else if (event.key === 'End') next = list.at(-1);
		else if (event.key === 'Tab') close(false);
		if (next) {
			event.preventDefault();
			event.stopPropagation();
			next.focus();
		}
	}

	$effect(() => {
		if (!open) return;
		const onPointer = (event: PointerEvent) => {
			const target = event.target as Node;
			if (!panel?.contains(target) && !trigger?.contains(target)) close(false);
		};
		const onKey = (event: KeyboardEvent) => {
			if (event.key === 'Escape') {
				event.preventDefault();
				close();
			}
		};
		const onBack = (event: Event) => {
			event.preventDefault();
			close();
		};
		document.addEventListener('pointerdown', onPointer, true);
		window.addEventListener('keydown', onKey);
		window.addEventListener('spatialback', onBack);
		return () => {
			document.removeEventListener('pointerdown', onPointer, true);
			window.removeEventListener('keydown', onKey);
			window.removeEventListener('spatialback', onBack);
		};
	});
</script>

{#if entries.length > 0}
	<div class="relative">
		<button
			bind:this={trigger}
			type="button"
			aria-haspopup="menu"
			aria-expanded={open}
			aria-label={t('details.more')}
			title={t('details.more')}
			onclick={() => (open ? close(false) : void openMenu('none'))}
			onkeydown={onTriggerKey}
			data-testid="more-menu"
			class="grid place-items-center rounded-full text-neutral-100 transition-colors hover:text-gold focus-visible:text-gold focus-visible:outline-2 focus-visible:outline-gold {compact
				? 'size-9 bg-black/60 backdrop-blur hover:bg-black/80 focus-visible:bg-black/90'
				: 'size-11 hover:bg-white/10 focus-visible:bg-white/15'}"
		>
			<Icon name="more" class={compact ? 'size-5' : 'size-6'} />
		</button>
		{#if open}
			<!-- Phones: a dimmed page behind the sheet (a tap closes it). -->
			<div class="more-backdrop fixed inset-0 z-[29] bg-black/50 sm:hidden" aria-hidden="true"></div>
			<div
				bind:this={panel}
				role="menu"
				tabindex="-1"
				aria-label={t('details.more')}
				use:navScope={{ autofocus: true }}
				onkeydown={onMenuKey}
				data-testid="more-menu-panel"
				class="more-panel fixed inset-x-0 bottom-0 z-30 max-h-[70dvh] overflow-y-auto rounded-t-2xl border-t border-white/10 bg-neutral-900/98 p-2 pb-[max(0.5rem,env(safe-area-inset-bottom))] shadow-[0_-10px_40px_rgb(0_0_0/0.6)] sm:absolute sm:inset-x-auto sm:top-full sm:right-0 sm:bottom-auto sm:mt-2 sm:max-h-none sm:min-w-56 sm:rounded-md sm:border sm:p-0 sm:py-1 sm:backdrop-blur"
			>
				{#each entries as entry, i (entry.id ?? entry.labelKey)}
					<button
						type="button"
						role="menuitem"
						disabled={entry.disabled}
						onclick={() => choose(entry)}
						data-entry={entry.id ?? entry.labelKey}
						style:--i={i}
						class="more-item flex w-full items-center gap-3 rounded-lg px-4 py-3 text-left text-sm hover:bg-white/10 focus-visible:bg-white/10 focus-visible:outline-none disabled:opacity-50 sm:rounded-none sm:py-2.5 {entry.danger
							? 'text-red-300 hover:text-red-200 focus-visible:text-red-200'
							: 'text-neutral-100 hover:text-gold focus-visible:text-gold'}"
					>
						{#if entry.icon}<Icon name={entry.icon} class="size-4.5 shrink-0" />{/if}
						{t(entry.labelKey)}
					</button>
				{/each}
			</div>
		{/if}
	</div>
{/if}

<style>
	/* Grows from the button (top right) on wide screens, slides up on phones. */
	.more-panel {
		transform-origin: top right;
		animation: more-in 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
	}
	.more-item {
		animation: more-item-in 200ms ease-out both;
		animation-delay: calc(40ms + var(--i, 0) * 25ms);
	}
	.more-backdrop {
		animation: more-fade 160ms ease-out;
	}
	@keyframes more-in {
		from {
			opacity: 0;
			transform: translateY(1.5rem);
		}
	}
	@media (min-width: 640px) {
		@keyframes more-in {
			from {
				opacity: 0;
				transform: scale(0.94) translateY(-4px);
			}
		}
	}
	@keyframes more-item-in {
		from {
			opacity: 0;
			transform: translateY(-4px);
		}
	}
	@keyframes more-fade {
		from {
			opacity: 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.more-panel {
			animation: more-fade 120ms linear;
		}
		.more-item {
			animation: none;
		}
	}
</style>
