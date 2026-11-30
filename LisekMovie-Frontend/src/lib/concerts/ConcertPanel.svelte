<!--
  Faza 28 — on a concert's detail page: artist, venue, date, the set list
  (each song opens the player there) and, for an administrator, editing.
  Renders nothing for an item that is not a concert.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { getLocale, t } from '$lib/i18n';
	import { clock, concertDate, fetchConcert, saveConcert, type ConcertDetail, type ConcertInfo } from './api';

	let { itemId, token, admin = false }: { itemId: string; token: string; admin?: boolean } = $props();

	let detail = $state<ConcertDetail | null>(null);
	let form = $state<ConcertInfo | null>(null);
	let saving = $state(false);
	let errorKey = $state<string | null>(null);

	$effect(() => {
		const id = itemId;
		let alive = true;
		detail = null;
		fetchConcert(token, id)
			.then((d) => alive && (detail = d))
			.catch(() => undefined);
		return () => {
			alive = false;
		};
	});

	function edit() {
		if (!detail) return;
		const { artist, title, venue, date, year, genre, description } = detail;
		form = { artist: artist ?? '', title, venue: venue ?? '', date: date ?? '', year: year ?? null, genre: genre ?? '', description: description ?? '' };
		errorKey = null;
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!form || !detail) return;
		saving = true;
		errorKey = null;
		try {
			const blank = (v: string | null | undefined) => (v && v.trim() ? v.trim() : null);
			const saved = await saveConcert(token, itemId, {
				...form,
				artist: blank(form.artist),
				venue: blank(form.venue),
				date: blank(form.date),
				genre: blank(form.genre),
				description: blank(form.description),
				year: form.year ? Number(form.year) : null
			});
			detail = { ...detail, ...saved };
			form = null;
		} catch {
			errorKey = 'concerts.save_failed';
		} finally {
			saving = false;
		}
	}

	function watchAt(seconds: number): string {
		return resolve('/watch/[id]', { id: itemId }) + `?t=${Math.floor(seconds)}`;
	}

	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold';
</script>

{#if detail}
	<section class="mt-8 rounded-lg border border-white/10 bg-surface/60 p-4" aria-label={t('concerts.about')}>
		<div class="flex flex-wrap items-start justify-between gap-3">
			<dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
				{#if detail.artist}<dt class="text-neutral-400">{t('concerts.artist')}</dt><dd class="text-neutral-100">{detail.artist}</dd>{/if}
				{#if detail.venue}<dt class="text-neutral-400">{t('concerts.venue')}</dt><dd class="text-neutral-100">{detail.venue}</dd>{/if}
				{#if detail.date || detail.year}<dt class="text-neutral-400">{t('concerts.date')}</dt><dd class="text-neutral-100">{concertDate(detail, getLocale())}</dd>{/if}
				{#if detail.genre}<dt class="text-neutral-400">{t('concerts.genre')}</dt><dd class="text-neutral-100">{detail.genre}</dd>{/if}
			</dl>
			{#if admin && !form}<button type="button" class="rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim" onclick={edit}>{t('concerts.edit')}</button>{/if}
		</div>
		{#if detail.description && !form}<p class="mt-3 text-sm whitespace-pre-line text-neutral-300">{detail.description}</p>{/if}

		{#if form}
			<form class="mt-4 grid gap-3 sm:grid-cols-2" onsubmit={save}>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('concerts.artist')}<input class={field} maxlength="300" bind:value={form.artist} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('concerts.title')}<input class={field} maxlength="300" required bind:value={form.title} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('concerts.venue')}<input class={field} maxlength="300" bind:value={form.venue} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('concerts.date')}<input class={field} type="date" bind:value={form.date} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('concerts.year')}<input class={field} type="number" min="1900" max="2200" bind:value={form.year} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">{t('concerts.genre')}<input class={field} maxlength="100" bind:value={form.genre} /></label>
				<label class="flex flex-col gap-1 text-sm text-neutral-300 sm:col-span-2">{t('concerts.description')}<textarea class={field} rows="4" bind:value={form.description}></textarea></label>
				{#if errorKey}<p class="text-sm text-red-400 sm:col-span-2" role="alert">{t(errorKey)}</p>{/if}
				<div class="flex gap-2 sm:col-span-2">
					<button type="submit" disabled={saving} class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black disabled:opacity-50">{t('concerts.save')}</button>
					<button type="button" class="rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200" onclick={() => (form = null)}>{t('concerts.cancel')}</button>
				</div>
			</form>
		{/if}

		{#if detail.set_list.length > 0}
			<h3 class="mt-5 text-base font-semibold text-neutral-100">{t('concerts.set_list')}</h3>
			<ol class="mt-2 divide-y divide-white/5 text-sm">
				{#each detail.set_list as song, i (i)}
					<li>
						<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- watchAt() builds on resolve() -->
						<a class="flex items-center gap-3 py-1.5 hover:text-gold" href={watchAt(song.start_seconds)}>
							<span class="w-6 text-right text-neutral-500 tabular-nums">{i + 1}</span>
							<span class="min-w-0 flex-1 truncate text-neutral-100">{song.title}</span>
							{#if song.performer}<span class="hidden truncate text-neutral-500 sm:inline">{song.performer}</span>{/if}
							<span class="text-neutral-400 tabular-nums">{clock(song.start_seconds)}</span>
						</a>
					</li>
				{/each}
			</ol>
			<p class="mt-1 text-xs text-neutral-500">{t(`concerts.source.${detail.set_list_source}`)}</p>
		{/if}
	</section>
{/if}
