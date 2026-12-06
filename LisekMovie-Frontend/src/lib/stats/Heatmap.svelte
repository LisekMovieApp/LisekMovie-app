<!--
  Faza 35 — weekday × hour heat map (Monday first, hours 0–23 in the
  statistics time zone). The busier the hour, the stronger the gold.
  Each cell names its value; a hidden table repeats them for screen
  readers. The three busiest hours are listed under the map.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import type { HeatCell } from './api';
	import { formatDuration } from './format';

	let {
		cells,
		title,
		color = '#bda24d'
	}: { cells: HeatCell[]; title: string; color?: string } = $props();

	const DAYS = [1, 2, 3, 4, 5, 6, 7];
	const HOURS = Array.from({ length: 24 }, (_, h) => h);
	const grid = $derived.by(() => {
		const out: number[][] = DAYS.map(() => HOURS.map(() => 0));
		for (const c of cells)
			if (c.weekday >= 1 && c.weekday <= 7 && c.hour >= 0 && c.hour < 24)
				out[c.weekday - 1][c.hour] = c.seconds;
		return out;
	});
	const max = $derived(Math.max(0, ...grid.flat()));
	const peaks = $derived(
		cells
			.filter((c) => c.seconds > 0)
			.toSorted((a, b) => b.seconds - a.seconds)
			.slice(0, 3)
	);
	const dayName = (d: number) => t(`analytics.weekdays.${d}`);
</script>

<div class="heatmap overflow-x-auto">
	<svg
		data-chart
		viewBox="0 0 520 170"
		class="h-auto w-full min-w-[30rem]"
		role="img"
		aria-label={title}
	>
		{#each DAYS as d, di (d)}
			<text x="34" y={14 + di * 21 + 12} text-anchor="end" class="fill-neutral-400 text-[10px]"
				>{t(`analytics.weekdays_short.${d}`)}</text
			>
			{#each HOURS as h (h)}
				{@const v = grid[di][h]}
				<rect
					x={40 + h * 20}
					y={14 + di * 21}
					width="18"
					height="19"
					rx="3"
					fill={v > 0 ? color : 'rgba(255,255,255,0.05)'}
					opacity={v > 0 ? 0.15 + 0.85 * (v / (max || 1)) : 1}
				>
					<title>{dayName(d)} {h}:00 — {formatDuration(v)}</title>
				</rect>
			{/each}
		{/each}
		{#each [0, 3, 6, 9, 12, 15, 18, 21] as h (h)}
			<text
				x={40 + h * 20 + 9}
				y="10"
				text-anchor="middle"
				class="fill-neutral-500 text-[9px] tabular-nums">{h}</text
			>
		{/each}
	</svg>
	{#if peaks.length}
		<p class="mt-2 text-xs text-neutral-400">
			{t('analytics.peak_hours')}
			{#each peaks as p, i (`${p.weekday}-${p.hour}`)}
				<span class="text-neutral-200">{dayName(p.weekday)} {p.hour}:00–{p.hour + 1}:00</span>{i <
				peaks.length - 1
					? ', '
					: ''}
			{/each}
		</p>
	{/if}
	<div class="sr-only">
		<table>
			<caption>{title}</caption>
			<thead
				><tr
					><th scope="col">{t('analytics.day')}</th>{#each HOURS as h (h)}<th scope="col">{h}</th
						>{/each}</tr
				></thead
			>
			<tbody>
				{#each DAYS as d, di (d)}
					<tr
						><th scope="row">{dayName(d)}</th>{#each HOURS as h (h)}<td
								>{formatDuration(grid[di][h])}</td
							>{/each}</tr
					>
				{/each}
			</tbody>
		</table>
	</div>
</div>
