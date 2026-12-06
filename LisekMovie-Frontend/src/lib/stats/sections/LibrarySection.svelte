<!--
  Faza 35 — Libraries: what each holds, counted in the table of its type
  (films and episodes, series; tracks, albums, artists; audiobooks;
  e-books; IPTV channels), total size and length; formats, codecs and
  resolutions; recent scans; things that need attention.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import StatsCard from '../StatsCard.svelte';
	import BarList from '../BarList.svelte';
	import { Loader } from '../loader.svelte';
	import { statsGet, type LibraryStatsResponse } from '../api';
	import { libraryLook, paletteColor } from '../colors';
	import { formatBytes, formatDateTime, formatDuration, formatNumber } from '../format';
	import { kindLabel, libraryTypeLabel } from '../labels';

	let { token, query }: { token: string; query: string } = $props();

	const data = new Loader<LibraryStatsResponse>((qs) => statsGet(token, 'library', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	const d = $derived(data.data);
	const loading = $derived(data.loading && !d);
	const GROUPS = [
		'resolution',
		'video_codec',
		'audio_codec',
		'container',
		'music_codec',
		'audiobook_codec',
		'ebook_format'
	];
	const formats = $derived(
		GROUPS.map((g) => ({
			group: g,
			rows: (d?.formats ?? [])
				.filter((f) => f.key.startsWith(`${g}:`))
				.map((f) => ({ key: f.key.slice(g.length + 1), count: f.sessions }))
		})).filter((g) => g.rows.length > 0)
	);
	const statusTone: Record<string, string> = {
		completed: 'text-emerald-300',
		failed: 'text-red-300',
		running: 'text-sky-300',
		queued: 'text-neutral-400'
	};
	/** Counts of a library in its own words ("120 films", "34 albums · 412 tracks"). */
	function counts(type: string, items: number, groups: number, people: number): string {
		const n = formatNumber;
		switch (type) {
			case 'music':
				return t('analytics.lib.music', {
					artists: n(people),
					albums: n(groups),
					tracks: n(items)
				});
			case 'tv_shows':
				return t('analytics.lib.tv_shows', { series: n(groups), episodes: n(items) });
			case 'audiobooks':
				return t('analytics.lib.audiobooks', { books: n(items), authors: n(people) });
			case 'ebooks':
				return t('analytics.lib.ebooks', { books: n(items), authors: n(people) });
			case 'live_tv':
				return t('analytics.lib.live_tv', { channels: n(items) });
			case 'concerts':
				return t('analytics.lib.concerts', { concerts: n(items) });
			default:
				return t('analytics.lib.movies', { movies: n(items) });
		}
	}
</script>

<div class="flex flex-col gap-5">
	<StatsCard
		title={t('analytics.libraries')}
		subtitle={t('analytics.libraries_hint')}
		{loading}
		error={data.error}
		onretry={data.retry}
		empty={d?.libraries.length === 0}
		skeleton="list"
	>
		<div class="overflow-x-auto">
			<table class="w-full min-w-[44rem] text-left text-sm">
				<thead class="text-xs text-neutral-400">
					<tr>
						<th class="py-2 pr-3 font-normal">{t('analytics.col.library')}</th>
						<th class="py-2 pr-3 font-normal">{t('analytics.col.contents')}</th>
						<th class="py-2 pr-3 text-right font-normal">{t('analytics.col.size')}</th>
						<th class="py-2 text-right font-normal">{t('analytics.col.length')}</th>
					</tr>
				</thead>
				<tbody>
					{#each d?.libraries ?? [] as lib (lib.id)}
						{@const look = libraryLook(lib.library_type)}
						<tr class="border-t border-white/5">
							<td class="py-2 pr-3">
								<span class="flex items-center gap-2.5">
									<span
										class="grid size-8 shrink-0 place-items-center rounded"
										style:background="{look.color}26"
										style:color={look.color}><Icon name={look.icon} class="size-4" /></span
									>
									<span class="min-w-0">
										<span class="block truncate font-medium">{lib.name}</span>
										<span class="block truncate text-xs text-neutral-500"
											>{libraryTypeLabel(lib.library_type)}{lib.subtitle
												? ` · ${lib.subtitle}`
												: ''}</span
										>
									</span>
								</span>
							</td>
							<td class="py-2 pr-3 text-neutral-300"
								>{counts(lib.library_type, lib.items, lib.groups, lib.people)}</td
							>
							<td class="py-2 pr-3 text-right tabular-nums"
								>{lib.size_bytes > 0 ? formatBytes(lib.size_bytes) : '–'}</td
							>
							<td class="py-2 text-right tabular-nums"
								>{lib.duration_seconds > 0 ? formatDuration(lib.duration_seconds) : '–'}</td
							>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	</StatsCard>

	{#if formats.length || loading}
		<div class="stats-grid grid gap-5">
			{#each loading ? [{ group: 'resolution', rows: [] }] : formats as f (f.group)}
				<StatsCard
					title={t(`analytics.formats.${f.group}`)}
					{loading}
					error={data.error}
					onretry={data.retry}
					skeleton="list"
				>
					<BarList
						label={t(`analytics.formats.${f.group}`)}
						items={f.rows.map((r, i) => ({
							key: r.key,
							label: r.key === 'unknown' ? t('analytics.unknown') : r.key.toUpperCase(),
							value: r.count,
							display: formatNumber(r.count),
							color: paletteColor(i)
						}))}
					/>
				</StatsCard>
			{/each}
		</div>
	{/if}

	<div class="grid gap-5 xl:grid-cols-2">
		<StatsCard
			title={t('analytics.attention')}
			subtitle={t('analytics.attention_hint')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.attention.length === 0}
			emptyText={t('analytics.attention_none')}
			skeleton="list"
		>
			<ul class="flex flex-col gap-3">
				{#each d?.attention ?? [] as a (`${a.issue}-${a.kind}`)}
					<li class="rounded-lg bg-white/5 p-3">
						<p class="flex items-center justify-between gap-3 text-sm">
							<span class="flex items-center gap-2"
								><Icon name="info" class="size-4 text-amber-300" />{t(
									`analytics.issues.${a.issue}`
								)} · {kindLabel(a.kind === 'video' ? 'movie' : a.kind)}</span
							>
							<span class="font-semibold tabular-nums">{formatNumber(a.count)}</span>
						</p>
						{#if a.examples.length}<p class="mt-1 truncate text-xs text-neutral-500">
								{t('analytics.for_example', { list: a.examples.join(', ') })}
							</p>{/if}
					</li>
				{/each}
			</ul>
		</StatsCard>
		<StatsCard
			title={t('analytics.scans')}
			{loading}
			error={data.error}
			onretry={data.retry}
			empty={d?.scans.length === 0}
			skeleton="list"
		>
			<ul class="flex flex-col divide-y divide-white/5 text-sm">
				{#each d?.scans ?? [] as scan (scan.id)}
					<li class="flex items-start justify-between gap-3 py-2">
						<span class="min-w-0">
							<span class="block truncate">{scan.library}</span>
							<span class="block text-xs text-neutral-500"
								>{formatDateTime(scan.created_at)} · {t('analytics.scan_sub', {
									files: scan.files_found,
									matched: scan.metadata_matched,
									unrecognized: scan.unrecognized,
									failed: scan.probe_failed
								})}</span
							>
							{#if scan.error}<span class="block truncate text-xs text-red-300">{scan.error}</span
								>{/if}
						</span>
						<span class="shrink-0 text-xs {statusTone[scan.status] ?? 'text-neutral-400'}"
							>{t(`analytics.scan_status.${scan.status}`)}</span
						>
					</li>
				{/each}
			</ul>
		</StatsCard>
	</div>
</div>
