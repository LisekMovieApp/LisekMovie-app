<!--
  Faza 36 — a library's "Shuffle": plays a random film, or a random
  series and one of its episodes, right away (`/watch/{id}`). By default
  titles the viewer has not watched come first; the small menu next to
  it switches to "anything" (remembered in this browser). Disabled with
  a reason when the library is empty.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import { NothingToShuffleError, fetchRandomPick } from './api';

	let { libraryId, total }: { libraryId: string; total: number | null } = $props();

	const STORAGE_KEY = 'lisek.shuffle.unwatched';
	let preferUnwatched = $state(true);
	let busy = $state(false);
	let open = $state(false);
	let root = $state<HTMLElement>();
	const empty = $derived(total === 0);

	onMount(() => {
		try {
			preferUnwatched = localStorage.getItem(STORAGE_KEY) !== '0';
		} catch {
			/* default */
		}
	});

	function choose(value: boolean) {
		preferUnwatched = value;
		open = false;
		try {
			localStorage.setItem(STORAGE_KEY, value ? '1' : '0');
		} catch {
			/* not remembered */
		}
	}

	async function shuffle() {
		if (busy || empty) return;
		busy = true;
		try {
			const pick = await fetchRandomPick(
				getSessionCookieClientSide() ?? '',
				libraryId,
				preferUnwatched
			);
			await goto(resolve('/watch/[id]', { id: pick.item_id }));
		} catch (error) {
			showToast(
				'error',
				t(
					error instanceof NothingToShuffleError
						? 'library.shuffle_empty'
						: 'library.shuffle_failed'
				)
			);
		} finally {
			busy = false;
		}
	}

	function onwindowclick(event: MouseEvent) {
		if (open && root && !root.contains(event.target as Node)) open = false;
	}
</script>

<svelte:window onclick={onwindowclick} onkeydown={(e) => e.key === 'Escape' && (open = false)} />

<div class="relative flex" bind:this={root}>
	<button
		type="button"
		disabled={busy || empty}
		title={empty
			? t('library.shuffle_empty')
			: preferUnwatched
				? t('library.shuffle_hint_unwatched')
				: t('library.shuffle_hint_all')}
		aria-label={empty
			? t('library.shuffle_empty')
			: preferUnwatched
				? t('library.shuffle_hint_unwatched')
				: t('library.shuffle_hint_all')}
		aria-busy={busy}
		onclick={shuffle}
		class="flex items-center gap-1.5 rounded-l-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 transition-colors hover:border-gold hover:text-gold disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:border-neutral-700 disabled:hover:text-neutral-200"
	>
		<Icon
			name={busy ? 'refresh' : 'shuffle'}
			class="size-4 {busy ? 'animate-spin motion-reduce:animate-none' : ''}"
		/>
		{t('library.shuffle')}
	</button>
	<button
		type="button"
		disabled={empty}
		aria-haspopup="menu"
		aria-expanded={open}
		aria-label={t('library.shuffle_options')}
		onclick={() => (open = !open)}
		class="grid place-items-center rounded-r-md border border-l-0 border-neutral-700 px-1.5 text-neutral-300 hover:border-gold hover:text-gold disabled:cursor-not-allowed disabled:opacity-50"
	>
		<Icon name="chevron_right" class="size-3.5 rotate-90" />
	</button>
	{#if open}
		<div
			role="menu"
			aria-label={t('library.shuffle_options')}
			class="absolute top-full left-0 z-30 mt-1 w-60 rounded-lg bg-neutral-900 p-1 text-sm shadow-2xl ring-1 ring-white/15"
		>
			{#each [true, false] as value (value)}
				<button
					type="button"
					role="menuitemradio"
					aria-checked={preferUnwatched === value}
					onclick={() => choose(value)}
					class="flex w-full items-center gap-2 rounded px-3 py-2 text-left hover:bg-white/5"
				>
					<Icon
						name="check"
						class="size-4 shrink-0 {preferUnwatched === value ? 'text-gold' : 'invisible'}"
					/>
					{value ? t('library.shuffle_unwatched') : t('library.shuffle_all')}
				</button>
			{/each}
		</div>
	{/if}
</div>
