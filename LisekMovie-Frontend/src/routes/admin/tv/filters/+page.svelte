<!--
  Faza 27 — saved filters: a slot source that picks films and episodes by
  library, genre, tags, years and rating. What matches is worked out at
  every build, so a filter follows the libraries by itself.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { fetchLibraries, type Library } from '$lib/admin/libraries';
	import { libraryLabel } from '$lib/libraries/types';
	import {
		blankFilter,
		deleteFilter,
		errorCode,
		fetchFilters,
		filterProblem,
		previewFilter,
		saveFilter,
		words,
		type FilterPreview,
		type TvFilter
	} from '$lib/tv/api';

	let token = $state('');
	type Saved = TvFilter & { id: string };
	let filters = $state<Saved[]>([]);
	let libraries = $state<Library[]>([]);
	let loading = $state(true);
	let loadFailed = $state(false);
	let errorKey = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let form = $state<TvFilter | null>(null);
	let genresText = $state('');
	let tagsText = $state('');
	let saving = $state(false);
	let confirmingId = $state<string | null>(null);
	let previews = $state<Record<string, FilterPreview | 'failed'>>({});

	const draft = $derived(form ? { ...form, genres: words(genresText), tags: words(tagsText) } : null);
	const problem = $derived(draft ? filterProblem(draft) : null);

	async function load() {
		loading = true;
		try {
			const [list, libs] = await Promise.all([fetchFilters(token), fetchLibraries(token).catch(() => [] as Library[])]);
			filters = list as Saved[];
			libraries = libs.filter((l) => l.library_type === 'movies' || l.library_type === 'tv_shows' || l.library_type === 'concerts');
			loadFailed = false;
			for (const f of filters) void refreshPreview(f.id);
		} catch {
			loadFailed = true;
		} finally {
			loading = false;
		}
	}

	async function refreshPreview(id: string) {
		try {
			previews = { ...previews, [id]: await previewFilter(token, id) };
		} catch {
			previews = { ...previews, [id]: 'failed' };
		}
	}

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void load();
	});

	function edit(filter: TvFilter | null) {
		errorKey = null;
		notice = null;
		form = filter ? { ...filter } : blankFilter();
		genresText = (form.genres ?? []).join(', ');
		tagsText = (form.tags ?? []).join(', ');
	}

	function toggle(list: string[], value: string): string[] {
		return list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
	}

	const numberOrNull = (value: unknown): number | null =>
		value === '' || value === null || value === undefined || Number.isNaN(Number(value)) ? null : Number(value);

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (!draft || problem) return;
		saving = true;
		errorKey = null;
		try {
			const saved = await saveFilter(token, {
				...draft,
				name: draft.name.trim(),
				year_from: numberOrNull(draft.year_from),
				year_to: numberOrNull(draft.year_to),
				min_rating: numberOrNull(draft.min_rating)
			});
			form = null;
			notice = 'tv_admin.filter_saved';
			await load();
			if (saved.id) void refreshPreview(saved.id);
		} catch (error) {
			errorKey = errorCode(error) === 'name_taken' ? 'tv_admin.errors.name_taken' : 'tv_admin.errors.save_failed';
		} finally {
			saving = false;
		}
	}

	async function remove(filter: Saved) {
		if (confirmingId !== filter.id) {
			confirmingId = filter.id;
			return;
		}
		confirmingId = null;
		try {
			await deleteFilter(token, filter.id);
			await load();
		} catch {
			errorKey = 'tv_admin.errors.delete_failed';
		}
	}

	function summary(f: TvFilter): string {
		const parts: string[] = [f.item_types.map((k) => t(`tv_admin.item_type.${k}`)).join(' + ')];
		if (f.genres?.length) parts.push(f.genres.join(', '));
		if (f.tags?.length) parts.push(f.tags.join(', '));
		if (f.year_from || f.year_to) parts.push(t('tv_admin.filter_years', { from: f.year_from ?? '…', to: f.year_to ?? '…' }));
		if (f.min_rating !== null && f.min_rating !== undefined) parts.push(t('tv_admin.filter_rating', { rating: f.min_rating }));
		if (f.library_ids?.length) parts.push(t('tv_admin.filter_libraries', { count: f.library_ids.length }));
		return parts.join(' · ');
	}

	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold';
	const button = 'rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim disabled:opacity-50';
</script>

<svelte:head><title>{t('tv_admin.tab_filters')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 py-8 md:px-8">
	<div class="mx-auto max-w-5xl">
		<div class="flex flex-wrap items-center justify-between gap-3">
			<div>
				<h1 class="text-2xl font-semibold text-neutral-100">{t('tv_admin.tab_filters')}</h1>
				<p class="mt-1 text-sm text-neutral-400">{t('tv_admin.filters_hint')}</p>
			</div>
			<button type="button" class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim" onclick={() => edit(null)}>
				{t('tv_admin.add_filter')}
			</button>
		</div>
		{#if errorKey}<p role="alert" class="mt-3 text-sm text-red-400">{t(errorKey)}</p>{/if}
		{#if notice}<p role="status" class="mt-3 text-sm text-green-400">{t(notice)}</p>{/if}

		{#if form}
			<form onsubmit={submit} class="mt-6 grid gap-3 rounded-lg border border-white/10 bg-surface/60 p-4 sm:grid-cols-2">
				<label class="flex flex-col gap-1 text-sm text-neutral-300 sm:col-span-2">
					{t('tv_admin.filter_name')}
					<input class={field} maxlength="100" bind:value={form.name} required />
				</label>
				<fieldset class="flex flex-wrap gap-4 sm:col-span-2">
					<legend class="text-sm text-neutral-300">{t('tv_admin.filter_types')}</legend>
					{#each ['movie', 'episode'] as kind (kind)}
						<label class="flex items-center gap-2 text-sm text-neutral-300">
							<input type="checkbox" checked={form.item_types.includes(kind)} onchange={() => form && (form.item_types = toggle(form.item_types, kind))} />
							{t(`tv_admin.item_type.${kind}`)}
						</label>
					{/each}
				</fieldset>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">
					{t('tv_admin.filter_genres')}
					<input class={field} bind:value={genresText} placeholder={t('tv_admin.filter_words_placeholder')} />
				</label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">
					{t('tv_admin.filter_tags')}
					<input class={field} bind:value={tagsText} placeholder={t('tv_admin.filter_words_placeholder')} />
				</label>
				<div class="grid grid-cols-3 gap-3 sm:col-span-2">
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.filter_year_from')}
						<input type="number" min="1800" max="2200" class={field} bind:value={form.year_from} />
					</label>
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.filter_year_to')}
						<input type="number" min="1800" max="2200" class={field} bind:value={form.year_to} />
					</label>
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.filter_min_rating')}
						<input type="number" min="0" max="10" step="0.1" class={field} bind:value={form.min_rating} />
					</label>
				</div>
				<fieldset class="sm:col-span-2">
					<legend class="text-sm text-neutral-300">{t('tv_admin.filter_libraries_label')}</legend>
					<div class="mt-1 flex flex-wrap gap-3">
						{#each libraries as library (library.id)}
							<label class="flex items-center gap-2 text-sm text-neutral-300">
								<input
									type="checkbox"
									checked={(form.library_ids ?? []).includes(library.id)}
									onchange={() => form && (form.library_ids = toggle(form.library_ids ?? [], library.id))}
								/>
								{libraryLabel(library)}
							</label>
						{:else}
							<span class="text-xs text-neutral-500">{t('tv_admin.filter_no_libraries')}</span>
						{/each}
					</div>
					<p class="mt-1 text-xs text-neutral-500">{t('tv_admin.filter_libraries_hint')}</p>
				</fieldset>
				{#if problem}<p class="text-xs text-red-400 sm:col-span-2">{t(problem)}</p>{/if}
				<div class="flex gap-2 sm:col-span-2">
					<button type="submit" disabled={saving || !!problem} class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim disabled:opacity-50">
						{saving ? t('tv_admin.saving') : t('tv_admin.save')}
					</button>
					<button type="button" class={button} onclick={() => (form = null)}>{t('tv_admin.cancel')}</button>
				</div>
			</form>
		{/if}

		<section class="mt-6" aria-label={t('tv_admin.tab_filters')}>
			{#if loading}
				<p class="text-sm text-neutral-400">{t('admin.loading')}</p>
			{:else if loadFailed}
				<p class="text-sm text-red-400">{t('admin.load_failed')}</p>
				<button type="button" class="{button} mt-2" onclick={load}>{t('tv_admin.retry')}</button>
			{:else if filters.length === 0}
				<p class="text-sm text-neutral-400">{t('tv_admin.no_filters')}</p>
			{:else}
				<ul class="flex flex-col gap-2">
					{#each filters as filter (filter.id)}
						{@const preview = previews[filter.id]}
						<li class="rounded-lg border border-white/10 bg-surface/60 p-3">
							<div class="flex flex-wrap items-center gap-3">
								<div class="min-w-0 flex-1">
									<p class="font-medium text-neutral-100">{filter.name}</p>
									<p class="text-xs text-neutral-400">{summary(filter)}</p>
								</div>
								<button type="button" class={button} onclick={() => edit(filter)}>{t('tv_admin.edit')}</button>
								<button type="button" class="{button} {confirmingId === filter.id ? 'border-red-500 text-red-300' : ''}" onclick={() => remove(filter)}>
									{confirmingId === filter.id ? t('tv_admin.confirm_delete') : t('tv_admin.delete')}
								</button>
							</div>
							{#if preview === 'failed'}
								<p class="mt-1 text-xs text-red-400">{t('tv_admin.filter_preview_failed')}</p>
							{:else if preview}
								<p class="mt-1 text-xs text-neutral-300">
									{t('tv_admin.filter_matches', { count: preview.count })}{#if preview.titles.length > 0}: {preview.titles.join(', ')}{/if}
								</p>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
		</section>
	</div>
</main>
