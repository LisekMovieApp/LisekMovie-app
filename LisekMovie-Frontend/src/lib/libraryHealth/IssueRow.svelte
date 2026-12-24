<!--
  Faza 51 — one problem of a library: what it is, where, since when, and the
  repairs that make sense for its kind. Only shows and asks; the section
  does the work.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import { episodeCode, formatBytes } from '$lib/files/api';
	import { mergeKindOf, resolutionLabel, type HealthIssue } from './api';

	let {
		issue,
		selected,
		onselect,
		actions
	}: {
		issue: HealthIssue;
		selected: boolean;
		onselect: (on: boolean) => void;
		actions: Snippet;
	} = $props();

	const d = $derived(issue.details);
	const code = $derived(
		d.season != null && d.episode != null ? episodeCode(d.season, d.episode) : ''
	);
	/** Provider ids as people write them: "IMDb tt1337032". */
	const written = (list: Record<string, string> | undefined) =>
		Object.entries(list ?? {}).map(
			([kind, id]) =>
				`${{ imdb: 'IMDb', tmdb: 'TMDB', tvdb: 'TheTVDB', tvmaze: 'TVmaze' }[kind] ?? kind} ${id}`
		);
	const ids = $derived(written(d.ids));
	const dated = (title: string, year?: number | null) => (year ? `${title} (${year})` : title);
	const paths = $derived(d.path ? [d.path] : (d.paths ?? []));
	const missingPictures = $derived(
		issue.kind === 'missing_artwork'
			? (d.missing ?? []).map((m) => t(`library_health.artwork.${m}`)).join(', ')
			: ''
	);
</script>

<li class="flex flex-col gap-2 py-3 md:flex-row md:items-start" data-issue={issue.kind}>
	<input
		type="checkbox"
		class="mt-1 self-start accent-gold"
		checked={selected}
		onchange={(e) => onselect((e.currentTarget as HTMLInputElement).checked)}
		aria-label={issue.title}
	/>
	<div class="min-w-0 flex-1">
		<p class="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm font-medium text-neutral-100">
			{#if issue.item_id}
				<a
					href={resolve('/media/[id]', { id: issue.item_id })}
					class="min-w-0 break-words hover:text-gold hover:underline"
				>
					{issue.title}{code ? ` · ${code}` : ''}
				</a>
			{:else}
				<span class="min-w-0 break-all">{issue.title}</span>
			{/if}
			{#if mergeKindOf(issue.kind)}
				<span
					class="rounded-full px-2 text-xs font-normal {issue.confidence === 'high'
						? 'bg-red-500/20 text-red-200'
						: 'bg-amber-500/20 text-amber-200'}"
					data-confidence={issue.confidence}
				>
					{t(`library_health.confidence.${issue.confidence === 'high' ? 'high' : 'medium'}`)}
				</span>
			{/if}
			<span class="text-xs font-normal text-neutral-400">{issue.library_name}</span>
		</p>
		<p class="mt-0.5 text-xs text-neutral-300">
			{#if issue.kind === 'unmatched'}
				{t('library_health.kind.unmatched', {
					title: dated(d.asked_title ?? issue.title, d.year)
				})}
				{#if ids.length}<span class="text-neutral-400">
						{t('library_health.ids', { list: ids.join(', ') })}
					</span>{/if}
			{:else if issue.kind === 'doubtful_match'}
				{t('library_health.kind.doubtful_match', {
					found: dated(d.matched_title ?? '?', d.matched_year),
					title: dated(d.asked_title ?? issue.title, d.year)
				})}
			{:else if issue.kind === 'wrong_name_id'}
				{t('library_health.kind.wrong_name_id', {
					ids: written(d.wrong_ids).join(', '),
					found: dated(d.matched_title || '?', d.matched_year)
				})}
				{#if ids.length}<span class="text-neutral-400">
						{t('library_health.right_ids', { list: ids.join(', ') })}
					</span>{/if}
			{:else if issue.kind === 'missing_artwork'}
				{t('library_health.kind.missing_artwork', { list: missingPictures })}
			{:else if issue.kind === 'numbering_gap'}
				{t('library_health.kind.numbering_gap', {
					season: d.season ?? 0,
					list: (d.missing ?? []).join(', ')
				})}
			{:else if issue.kind === 'decode_warnings'}
				{t('library_health.kind.decode_warnings', { count: d.warnings ?? 0 })}
			{:else if issue.kind === 'unreadable' || issue.kind === 'pictures_failed'}
				{t(`library_health.kind.${issue.kind}`)}
				{t(`library_health.reason.${d.reason ?? 'unreadable'}`)}
			{:else if d.reasons?.length}
				{d.reasons.map((r) => t(`library_health.why.${r}`)).join(' ')}
			{:else}
				{t(`library_health.kind.${issue.kind}`)}
			{/if}
		</p>
		{#if d.members?.length}
			<ul class="mt-1 space-y-1 text-xs text-neutral-400">
				{#each d.members as m (m.id)}
					<li class="border-l-2 border-white/10 pl-2">
						<span class="text-neutral-200">{m.title}{m.year ? ` (${m.year})` : ''}</span>
						{#if issue.kind === 'duplicate_series'}
							<span>· {t('library_health.merge.episodes', { count: m.files })}</span>
						{:else}
							{#if m.height}<span>· {resolutionLabel(m.height)}</span>{/if}
							{#if m.size}<span>· {formatBytes(m.size)}</span>{/if}
						{/if}
						{#if m.path}<span class="block font-mono break-all text-neutral-500">
								{m.path}
							</span>{/if}
					</li>
				{/each}
			</ul>
		{/if}
		{#each paths as path (path)}
			<p class="mt-0.5 font-mono text-xs break-all text-neutral-500">{path}</p>
		{/each}
		{#if d.raw}
			<details class="mt-1 text-xs text-neutral-500">
				<summary class="cursor-pointer hover:text-neutral-300">{t('library_health.raw')}</summary>
				<p class="mt-1 font-mono break-all">{d.raw}</p>
			</details>
		{/if}
		<p class="mt-0.5 text-xs text-neutral-500">
			{t('library_health.since', { time: new Date(issue.first_seen_at).toLocaleDateString() })}
			{#if issue.status === 'ignored' && issue.ignored_by_name}
				· {t('library_health.ignored_by', { name: issue.ignored_by_name })}
			{/if}
		</p>
	</div>
	<div class="flex flex-wrap gap-1.5 md:max-w-[45%] md:justify-end">{@render actions()}</div>
</li>
