<!--
  Faza 30 — entries of a channel on a time axis, one row per few hours,
  coloured by kind (programme, ad, bumper, ident, filler). Hover shows the
  title and times; a click selects the entry for the inspector.
-->
<script lang="ts">
	import { getLocale, t } from '$lib/i18n';
	import type { FillerPreset, PlayoutEntry } from '../api';
	import { presetColor } from '../sets';
	import { KIND_COLORS, axis } from './studio.svelte';

	let {
		entries,
		from,
		hours,
		rowHours = 6,
		selected = null,
		presets = [],
		onselect
	}: {
		entries: PlayoutEntry[];
		from: Date;
		hours: number;
		rowHours?: number;
		selected?: PlayoutEntry | null;
		/** Faza 33: filler entries in the colour of their set. */
		presets?: FillerPreset[];
		onselect?: (entry: PlayoutEntry) => void;
	} = $props();

	const rows = $derived(
		Array.from({ length: Math.ceil(hours / rowHours) }, (_, i) => {
			const start = from.getTime() + i * rowHours * 3_600_000;
			const end = start + rowHours * 3_600_000;
			return { start, end, blocks: axis(entries, start, end) };
		})
	);
	const now = Date.now();
	const clock = (ms: number | string) =>
		new Date(ms).toLocaleTimeString(getLocale(), { hour: '2-digit', minute: '2-digit' });
	const day = (ms: number) => new Date(ms).toLocaleDateString(getLocale(), { weekday: 'short', day: 'numeric', month: 'numeric' });
	const KINDS = ['content', 'pre', 'post', 'mid', 'next', 'ident', 'tail', 'pad'] as const;
	const setOf = (entry: PlayoutEntry) => (entry.preset_id ? presets.find((p) => p.id === entry.preset_id) : undefined);
	/** Sets that appear on the axis, for the legend. */
	const shownSets = $derived(presets.filter((p) => entries.some((e) => e.preset_id === p.id)));
</script>

<div class="flex flex-wrap gap-3 text-xs text-neutral-400" aria-hidden="true">
	{#each KINDS as kind (kind)}
		<span class="flex items-center gap-1"><span class="inline-block size-3 rounded-sm {KIND_COLORS[kind]}"></span>{t(`tv_admin.entry_kind.${kind}`)}</span>
	{/each}
	{#each shownSets as set (set.id)}
		<span class="flex items-center gap-1" data-testid="timeline-set"><span class="inline-block size-3 rounded-sm" style:background-color={presetColor(set)}></span>{set.name}</span>
	{/each}
</div>

{#if entries.length === 0}
	<p class="mt-3 text-sm text-neutral-500">{t('tv_admin.timeline_empty')}</p>
{:else}
	<ol class="mt-3 flex flex-col gap-1.5" aria-label={t('tv_admin.timeline')}>
		{#each rows as row (row.start)}
			<li class="flex items-center gap-2">
				<span class="w-24 shrink-0 text-right text-[11px] text-neutral-500 tabular-nums">{day(row.start)} {clock(row.start)}</span>
				<div class="relative h-8 flex-1 overflow-hidden rounded bg-white/5">
					{#each row.blocks as b (b.item.starts_at + b.item.kind)}
						{@const set = setOf(b.item)}
						<button
							type="button"
							class="absolute inset-y-0 border-r border-black/40 {KIND_COLORS[b.item.kind] ?? 'bg-neutral-500'} {selected === b.item ? 'ring-2 ring-white ring-inset' : ''} hover:brightness-125"
							style="left: {b.left}%; width: {b.width}%"
							style:background-color={set ? presetColor(set) : undefined}
							title={`${clock(b.item.starts_at)}–${clock(b.item.ends_at)} · ${t(`tv_admin.entry_kind.${b.item.kind}`)} · ${b.item.title}${set ? ` · ${set.name}` : ''}`}
							aria-label={`${clock(b.item.starts_at)} ${b.item.title}`}
							onclick={() => onselect?.(b.item)}
						>
							{#if b.width > 6}<span class="block truncate px-1 text-left text-[11px] leading-8 text-white">{b.item.title}</span>{/if}
						</button>
					{/each}
					{#if now >= row.start && now < row.end}
						<span class="absolute inset-y-0 w-0.5 bg-red-500" style="left: {((now - row.start) / (row.end - row.start)) * 100}%" title={t('tv_admin.now')}></span>
					{/if}
				</div>
			</li>
		{/each}
	</ol>
{/if}
