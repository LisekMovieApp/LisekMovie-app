<!--
  Home. Faza 4 shipped the layout with skeletons; Faza 5 wires it to
  `GET /api/home`. Loads client-side via `onMount`, same pattern as the
  Admin Panel's tabs (`getSessionCookieClientSide` + a bare fetch) rather
  than a `+page.ts` load function — see `admin/plugins/+page.svelte`'s own
  comment for why this codebase prefers that over threading the session
  token through another layer of load functions for one page.

  `feed === null` (still loading, or the fetch failed) keeps every child
  component in its existing skeleton state; a successful-but-empty feed
  (nothing scanned into any library yet) replaces the whole page body with
  a friendly "add a library" message instead of an indefinite skeleton —
  the skeleton means "loading", not "empty forever".

  Faza 4: the hero rotates through the feed's hero plus the top
  recommendations, a "continue watching" row (from `/api/me/list`, fed by
  the player's telemetry) leads the rows, and the rows overlap the hero's
  bottom fade like VOD home screens do. A failed list fetch only hides
  that row.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { fetchHomeFeed, fetchLibraries, type HomeFeed, type LibrarySummary, type MediaItem } from '$lib/media/api';
	import { fetchMyList, type ListEntry } from '$lib/playback/api';
	import ContinueRow from '$lib/components/ContinueRow.svelte';
	import ContinueBooks from '$lib/home/ContinueBooks.svelte';
	import HeroBanner from '$lib/components/HeroBanner.svelte';
	import MediaRow from '$lib/components/MediaRow.svelte';
	import Top10Row from '$lib/components/Top10Row.svelte';

	let feed: HomeFeed | null = $state(null);
	let loadFailed = $state(false);
	let token = $state('');
	let continuing: ListEntry[] = $state([]);
	let libraries: LibrarySummary[] = $state([]);

	/** How many items the hero rotates through. */
	const HERO_ITEMS = 5;

	async function load() {
		const sessionToken = getSessionCookieClientSide();
		if (!sessionToken) return;
		token = sessionToken;

		loadFailed = false;
		fetchMyList(sessionToken)
			.then((entries) => (continuing = entries))
			.catch(() => (continuing = []));
		fetchLibraries(sessionToken)
			.then((list) => (libraries = list))
			.catch(() => (libraries = []));
		try {
			feed = await fetchHomeFeed(sessionToken);
		} catch {
			loadFailed = true;
		}
	}

	/** The feed's hero first, then distinct recommendations (popular, recent as fallbacks). */
	let heroItems = $derived.by((): MediaItem[] | null => {
		if (feed === null) return null;
		const picked: MediaItem[] = [];
		for (const candidate of [
			feed.hero,
			...feed.recommended,
			...feed.popular,
			...feed.recently_added
		]) {
			if (picked.length >= HERO_ITEMS) break;
			if (candidate && !picked.some((p) => p.id === candidate.id)) picked.push(candidate);
		}
		return picked;
	});

	onMount(load);

	/** No film or series in the feed (the hero and every row are empty). */
	const noVideo = $derived.by(() => {
		const loaded: HomeFeed | null = feed;
		if (loaded === null) return false;
		return loaded.hero === null && loaded.recently_added.length === 0 && loaded.top10.length === 0 && loaded.recommended.length === 0 && loaded.popular.length === 0;
	});
	/** Faza 33: only music / books here; the libraries are in the top bar. */
	const onlyOtherLibraries = $derived(noVideo && libraries.some((l) => l.library_type === 'music' || l.library_type === 'audiobooks' || l.library_type === 'ebooks'));

	let isEmpty = $derived.by(() => {
		const loaded = feed;
		if (loaded === null) return false;
		return (
			loaded.hero === null &&
			loaded.recently_added.length === 0 &&
			loaded.top10.length === 0 &&
			loaded.recommended.length === 0 &&
			loaded.popular.length === 0 &&
			// Faza 28: music, audiobook and e-book libraries have no video feed.
			!libraries.some((l) => l.library_type === 'music' || l.library_type === 'audiobooks' || l.library_type === 'ebooks')
		);
	});
</script>

{#if loadFailed}
	<main class="flex min-h-screen flex-col items-center justify-center gap-4 bg-base px-4">
		<p class="text-sm text-red-400">{t('home.load_failed')}</p>
		<button
			type="button"
			onclick={load}
			class="rounded-md border border-neutral-700 px-4 py-2 text-sm text-neutral-200 transition-colors hover:border-gold-dim"
		>
			{t('home.retry')}
		</button>
	</main>
{:else if isEmpty}
	<main
		class="flex min-h-screen flex-col items-center justify-center gap-3 bg-base px-4 text-center"
	>
		<h1 class="text-xl font-semibold text-neutral-100">{t('home.empty_title')}</h1>
		<p class="max-w-sm text-sm text-neutral-400">{t('home.empty_message')}</p>
		{#if page.data.user?.is_admin}
			<a
				href={resolve('/admin/libraries')}
				class="mt-2 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black transition-colors hover:bg-gold-dim"
			>
				{t('home.empty_go_to_libraries')}
			</a>
		{/if}
	</main>
{:else}
	<main class="min-h-screen bg-base pb-16">
		<HeroBanner items={heroItems} {token} />

		<div class="relative z-10 -mt-20 flex flex-col gap-6 md:-mt-32 md:gap-9">
			{#if onlyOtherLibraries && continuing.length === 0}
				<p class="px-4 text-sm text-neutral-400 md:px-12" data-testid="home-libraries-hint">{t('home.libraries_in_nav')}</p>
			{/if}
			<ContinueRow entries={continuing} {token} />
			<ContinueBooks {token} listen={libraries.some((l) => l.library_type === 'audiobooks')} read={libraries.some((l) => l.library_type === 'ebooks')} />
			<MediaRow titleKey="home.row_recently_added" items={feed?.recently_added ?? null} {token} />
			<Top10Row items={feed?.top10 ?? null} {token} />
			<MediaRow titleKey="home.row_recommended" items={feed?.recommended ?? null} {token} />
			<MediaRow titleKey="home.row_popular" items={feed?.popular ?? null} {token} />
		</div>
	</main>
{/if}
