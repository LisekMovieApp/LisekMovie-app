<!--
  Faza 28 — the home page's row of libraries: one tile per library with
  its type icon, name and subtitle. Hidden while loading or when empty.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import type { LibrarySummary } from '$lib/media/api';
	import { LIBRARY_TYPES } from './types';
	import LibraryTitle from './LibraryTitle.svelte';

	let { libraries }: { libraries: LibrarySummary[] } = $props();

	const iconOf = (type: string) => LIBRARY_TYPES.find((k) => k.type === type)?.icon ?? 'film';
	const shown = $derived(libraries.filter((l) => l.library_type !== 'live_tv'));
</script>

{#if shown.length > 0}
	<section class="px-4 md:px-12" aria-label={t('home.row_libraries')}>
		<h2 class="mb-3 text-lg font-semibold text-neutral-100 md:text-xl">{t('home.row_libraries')}</h2>
		<ul class="flex gap-3 overflow-x-auto pb-2">
			{#each shown as library (library.id)}
				<li class="shrink-0">
					<a
						href={resolve('/library/[id]', { id: library.id })}
						class="flex w-56 items-center gap-3 rounded-lg border border-white/10 bg-surface/70 px-4 py-3 text-sm text-neutral-100 transition-colors hover:border-gold-dim focus-visible:border-gold"
					>
						<Icon name={iconOf(library.library_type)} class="size-6 shrink-0 text-gold" />
						<LibraryTitle name={library.name} subtitle={library.subtitle} size="card" />
					</a>
				</li>
			{/each}
		</ul>
	</section>
{/if}
