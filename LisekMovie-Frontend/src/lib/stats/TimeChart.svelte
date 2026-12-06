<!--
  Faza 35 — a chart over time in plain SVG: stacked columns (one colour
  per series) or lines. The legend switches series on and off; hovering
  or focusing a column (arrow keys move between them) shows every value
  of that bucket. The Y axis has round ticks; X labels are thinned to fit.
  A visually hidden table carries the same numbers for screen readers.
  Columns and lines ease in, unless the system asks for reduced motion.
-->
<script lang="ts" module>
	export interface Series {
		key: string;
		label: string;
		color: string;
		values: number[];
	}
</script>

<script lang="ts">
	import { t } from '$lib/i18n';
	import { niceTicks } from './format';

	let {
		labels,
		series,
		format,
		axisFormat,
		mode = 'stacked',
		title,
		height = 220,
		axisUnit = 1
	}: {
		labels: string[];
		series: Series[];
		/** A value as text (tooltip, table). */
		format: (value: number) => string;
		/** An axis tick as text (default: `format`). */
		axisFormat?: (value: number) => string;
		mode?: 'stacked' | 'lines';
		title: string;
		height?: number;
		/** Ticks are round in this unit (3600: whole hours of seconds). */
		axisUnit?: number;
	} = $props();

	let width = $state(600);
	let hidden = $state<string[]>([]);
	let active = $state<number | null>(null);

	const shown = $derived(series.filter((s) => !hidden.includes(s.key)));
	const pad = { left: 52, right: 8, top: 10, bottom: 26 };
	const innerW = $derived(Math.max(10, width - pad.left - pad.right));
	const innerH = $derived(height - pad.top - pad.bottom);
	const n = $derived(labels.length);
	const totals = $derived(
		labels.map((_, i) => shown.reduce((sum, s) => sum + (s.values[i] ?? 0), 0))
	);
	const maxValue = $derived(
		mode === 'stacked' ? Math.max(0, ...totals) : Math.max(0, ...shown.flatMap((s) => s.values))
	);
	const ticks = $derived(niceTicks(maxValue / axisUnit, 4).map((v) => v * axisUnit));
	const top = $derived(ticks[ticks.length - 1] || 1);
	const slot = $derived(n > 0 ? innerW / n : innerW);
	const barW = $derived(Math.max(1, Math.min(48, slot * 0.72)));
	const y = (v: number) => pad.top + innerH - (v / top) * innerH;
	const x = (i: number) => pad.left + slot * i + slot / 2;
	const labelStep = $derived(Math.max(1, Math.ceil((n * 64) / innerW)));

	function stackAt(i: number) {
		let acc = 0;
		return shown.map((s) => {
			const v = s.values[i] ?? 0;
			const from = acc;
			acc += v;
			return { s, from, to: acc, v };
		});
	}

	function linePath(values: number[]): string {
		return values
			.map((v, i) => `${i === 0 ? 'M' : 'L'}${x(i).toFixed(1)},${y(v).toFixed(1)}`)
			.join(' ');
	}

	function toggle(key: string) {
		hidden = hidden.includes(key) ? hidden.filter((k) => k !== key) : [...hidden, key];
	}

	function onkey(event: KeyboardEvent) {
		if (n === 0) return;
		if (event.key === 'ArrowRight') active = Math.min(n - 1, (active ?? -1) + 1);
		else if (event.key === 'ArrowLeft') active = Math.max(0, (active ?? n) - 1);
		else if (event.key === 'Escape') active = null;
		else return;
		event.preventDefault();
	}

	const tipLeft = $derived(active === null ? 0 : Math.min(Math.max(x(active), 90), width - 90));
</script>

<div class="time-chart relative" bind:clientWidth={width}>
	{#if series.length > 1}
		<ul class="mb-2 flex flex-wrap gap-x-3 gap-y-1 text-xs" aria-label={t('analytics.legend')}>
			{#each series as s (s.key)}
				<li>
					<button
						type="button"
						class="flex items-center gap-1.5 rounded px-1 py-0.5 hover:bg-white/5 focus-visible:outline-2 focus-visible:outline-gold {hidden.includes(
							s.key
						)
							? 'text-neutral-500 line-through'
							: 'text-neutral-300'}"
						aria-pressed={!hidden.includes(s.key)}
						onclick={() => toggle(s.key)}
					>
						<span
							class="size-2.5 rounded-sm"
							style:background={s.color}
							style:opacity={hidden.includes(s.key) ? 0.3 : 1}
						></span>
						{s.label}
					</button>
				</li>
			{/each}
		</ul>
	{/if}
	<!-- Arrow keys move between buckets (the tooltip); the hidden table below has the same data. -->
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<svg
		data-chart
		{width}
		{height}
		role="img"
		aria-label={title}
		tabindex="0"
		class="block max-w-full focus-visible:outline-2 focus-visible:outline-gold"
		onkeydown={onkey}
		onmouseleave={() => (active = null)}
		onblur={() => (active = null)}
	>
		{#each ticks as tick (tick)}
			<line
				x1={pad.left}
				x2={width - pad.right}
				y1={y(tick)}
				y2={y(tick)}
				class="stroke-white/10"
				stroke-dasharray={tick === 0 ? '' : '3 4'}
			/>
			<text
				x={pad.left - 6}
				y={y(tick) + 4}
				text-anchor="end"
				class="fill-neutral-500 text-[10px] tabular-nums">{(axisFormat ?? format)(tick)}</text
			>
		{/each}
		{#each labels as label, i (i)}
			{#if i % labelStep === 0}
				<text x={x(i)} y={height - 8} text-anchor="middle" class="fill-neutral-500 text-[10px]"
					>{label}</text
				>
			{/if}
		{/each}
		{#if mode === 'stacked'}
			{#each labels as _, i (i)}
				{#each stackAt(i) as part (part.s.key)}
					{#if part.v > 0}
						<rect
							class="chart-grow"
							x={x(i) - barW / 2}
							y={y(part.to)}
							width={barW}
							height={Math.max(0.5, y(part.from) - y(part.to))}
							rx={part.to === totals[i] ? Math.min(3, barW / 3) : 0}
							fill={part.s.color}
							opacity={active === null || active === i ? 1 : 0.45}
						/>
					{/if}
				{/each}
			{/each}
		{:else}
			{#each shown as s (s.key)}
				<path
					class="chart-line"
					d={linePath(s.values)}
					fill="none"
					stroke={s.color}
					stroke-width="2"
					stroke-linejoin="round"
					stroke-linecap="round"
				/>
				{#if active !== null}
					<circle cx={x(active)} cy={y(s.values[active] ?? 0)} r="3.5" fill={s.color} />
				{/if}
			{/each}
		{/if}
		{#each labels as _, i (i)}
			<rect
				x={pad.left + slot * i}
				y={pad.top}
				width={slot}
				height={innerH}
				fill="transparent"
				role="presentation"
				onmouseenter={() => (active = i)}
			/>
		{/each}
		{#if active !== null && mode === 'lines'}
			<line
				x1={x(active)}
				x2={x(active)}
				y1={pad.top}
				y2={pad.top + innerH}
				class="stroke-white/30"
			/>
		{/if}
	</svg>
	{#if active !== null && labels[active] !== undefined}
		<div
			class="pointer-events-none absolute top-8 z-10 min-w-36 -translate-x-1/2 rounded-md bg-neutral-900/95 px-3 py-2 text-xs shadow-lg ring-1 ring-white/15"
			style:left={`${tipLeft}px`}
			role="status"
		>
			<p class="mb-1 font-medium text-neutral-100">{labels[active]}</p>
			{#each shown as s (s.key)}
				<p class="flex items-center justify-between gap-3 text-neutral-300">
					<span class="flex items-center gap-1.5"
						><span class="size-2 rounded-sm" style:background={s.color}></span>{s.label}</span
					>
					<span class="tabular-nums">{format(s.values[active] ?? 0)}</span>
				</p>
			{/each}
			{#if mode === 'stacked' && shown.length > 1}
				<p class="mt-1 flex justify-between gap-3 border-t border-white/10 pt-1 text-neutral-100">
					<span>{t('analytics.total')}</span><span class="tabular-nums"
						>{format(totals[active])}</span
					>
				</p>
			{/if}
		</div>
	{/if}
	<div class="sr-only">
		<table>
			<caption>{title}</caption>
			<thead>
				<tr
					><th scope="col">{t('analytics.period')}</th>{#each series as s (s.key)}<th scope="col"
							>{s.label}</th
						>{/each}</tr
				>
			</thead>
			<tbody>
				{#each labels as label, i (i)}
					<tr
						><th scope="row">{label}</th>{#each series as s (s.key)}<td
								>{format(s.values[i] ?? 0)}</td
							>{/each}</tr
					>
				{/each}
			</tbody>
		</table>
	</div>
</div>

<style>
	.chart-grow {
		transform-box: fill-box;
		transform-origin: bottom;
		animation: grow 420ms ease-out;
	}
	.chart-line {
		stroke-dasharray: 8000;
		animation: draw 700ms ease-out;
	}
	@keyframes grow {
		from {
			transform: scaleY(0);
		}
	}
	@keyframes draw {
		from {
			stroke-dashoffset: 8000;
		}
		to {
			stroke-dashoffset: 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.chart-grow,
		.chart-line {
			animation: none;
		}
	}
</style>
