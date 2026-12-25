<!--
  Faza 28 — a concerts library: 16:9 cards (the backdrop, else a frame of
  the video), artist chips to filter, sorting by the concert date or year.
-->
<script lang="ts">
	import ListError from '$lib/components/ListError.svelte';
	import { resolve } from '$app/paths';
	import { getLocale, t } from '$lib/i18n';
	import { imageUrl, withWidth } from '$lib/media/api';
	import LibraryTitle from '$lib/libraries/LibraryTitle.svelte';
	import { CONCERT_SORTS, concertDate, fetchConcerts, type ConcertList, type ConcertSort } from './api';

	let { libraryId, name, subtitle = null, token }: { libraryId: string; name: string; subtitle?: string | null; token: string } = $props();

	let list = $state<ConcertList | null>(null);
	let failed = $state<unknown>(null);
	let attempt = $state(0);
	let artist = $state<string | null>(null);
	let sort = $state<ConcertSort>('date_desc');
	let broken = $state<Record<string, number>>({});

	$effect(() => {
		const [id, who, order] = [libraryId, artist, sort];
		void attempt;
		let alive = true;
		failed = null;
		fetchConcerts(token, id, who, order)
			.then((data) => alive && (list = data))
			.catch((error) => alive && (failed = error ?? true));
		return () => {
			alive = false;
		};
	});

	/** The backdrop first, then a frame of the video, then a plain card. */
	function picture(id: string): string | null {
		const step = broken[id] ?? 0;
		if (step === 0) return withWidth(imageUrl(`/api/media/${id}/backdrop`, token), 500);
		if (step === 1) return withWidth(imageUrl(`/api/media/${id}/thumb`, token), 500);
		return null;
	}
</script>

<div class="mx-auto max-w-6xl px-4 md:px-8">
	<div class="flex flex-wrap items-end justify-between gap-3">
		<LibraryTitle {name} {subtitle} />
		<label class="flex items-center gap-2 text-sm text-neutral-400">
			{t('concerts.sort')}
			<select bind:value={sort} class="rounded-md border border-neutral-700 bg-black py-1.5 pr-8 pl-2 text-sm text-neutral-100">
				{#each CONCERT_SORTS as s (s)}<option value={s}>{t(`concerts.sorts.${s}`)}</option>{/each}
			</select>
		</label>
	</div>

	{#if failed}
		<div class="mt-6"><ListError error={failed} message={t('concerts.load_failed')} onretry={() => attempt++} /></div>
	{:else if list === null}
		<div class="mt-6 grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3">
			{#each { length: 6 } as _, i (i)}<div class="aspect-video animate-pulse rounded-lg bg-surface"></div>{/each}
		</div>
	{:else}
		{#if list.artists.length > 1}
			<div class="mt-4 flex flex-wrap gap-2" role="group" aria-label={t('concerts.artists')}>
				<button type="button" aria-pressed={artist === null} class="rounded-full px-3 py-1 text-sm {artist === null ? 'bg-gold text-black' : 'bg-white/5 text-neutral-300 hover:bg-white/10'}" onclick={() => (artist = null)}>
					{t('concerts.all_artists')}
				</button>
				{#each list.artists as a (a.name)}
					<button type="button" aria-pressed={artist === a.name} class="rounded-full px-3 py-1 text-sm {artist === a.name ? 'bg-gold text-black' : 'bg-white/5 text-neutral-300 hover:bg-white/10'}" onclick={() => (artist = a.name)}>
						{a.name} <span class="text-xs opacity-60">{a.count}</span>
					</button>
				{/each}
			</div>
		{/if}
		{#if list.items.length === 0}
			<p class="mt-8 text-sm text-neutral-400">{t('concerts.empty')}</p>
		{:else}
			<ul class="mt-6 grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3">
				{#each list.items as c (c.id)}
					{@const src = picture(c.id)}
					<li>
						<a href={resolve('/media/[id]', { id: c.id })} class="group block focus-visible:outline-none">
							<div class="relative aspect-video overflow-hidden rounded-lg bg-gradient-to-br from-neutral-800 to-neutral-950 ring-1 ring-white/10 transition group-hover:ring-gold/60 group-focus-visible:ring-2 group-focus-visible:ring-gold">
								{#if src}
									<img {src} alt="" loading="lazy" class="size-full object-cover" onerror={() => (broken = { ...broken, [c.id]: (broken[c.id] ?? 0) + 1 })} />
								{:else}
									<span class="absolute inset-0 grid place-items-center p-4 text-center text-lg font-semibold text-gold/80">{c.artist ?? c.title}</span>
								{/if}
								{#if c.progress && c.progress > 0}
									<span class="absolute inset-x-0 bottom-0 h-1 bg-white/20"><span class="block h-full bg-gold" style:width={`${Math.round(c.progress * 100)}%`}></span></span>
								{/if}
							</div>
							<p class="mt-2 truncate text-sm font-medium text-neutral-100">{c.title}</p>
							<p class="truncate text-xs text-neutral-400">
								{[c.artist, c.venue, concertDate(c, getLocale())].filter(Boolean).join(' · ')}
							</p>
						</a>
					</li>
				{/each}
			</ul>
		{/if}
	{/if}
</div>
