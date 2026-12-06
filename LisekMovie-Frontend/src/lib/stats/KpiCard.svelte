<!--
  Faza 35 — one key number: the value, its change against the previous
  period ("+12% vs previous 7 days", green up / red down — `invert` for
  numbers where less is better) and a sparkline of the period.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { change, formatChange } from './format';

	let {
		label,
		value,
		current,
		previous = null,
		spark = [],
		color = '#bda24d',
		compareLabel = '',
		hint = '',
		invert = false,
		loading = false
	}: {
		label: string;
		/** Formatted value. */
		value: string;
		current: number;
		/** The previous period's value; null hides the change. */
		previous?: number | null;
		spark?: number[];
		color?: string;
		/** "vs previous 7 days". */
		compareLabel?: string;
		hint?: string;
		invert?: boolean;
		loading?: boolean;
	} = $props();

	const delta = $derived(previous === null ? null : change(current, previous));
	const good = $derived(delta === null ? null : invert ? delta < 0 : delta > 0);
	const path = $derived.by(() => {
		if (spark.length < 2) return '';
		const max = Math.max(...spark, 0);
		const w = 100;
		const h = 28;
		return spark
			.map(
				(v, i) =>
					`${i === 0 ? 'M' : 'L'}${((i / (spark.length - 1)) * w).toFixed(2)},${(h - (max > 0 ? (v / max) * (h - 2) : 0) - 1).toFixed(2)}`
			)
			.join(' ');
	});
</script>

<div
	class="kpi flex min-w-0 flex-col rounded-xl bg-white/[0.04] p-4 ring-1 ring-white/10"
	title={hint || undefined}
>
	<p class="truncate text-xs text-neutral-400">{label}</p>
	{#if loading}
		<div class="mt-2 h-8 w-2/3 animate-pulse rounded bg-white/10 motion-reduce:animate-none"></div>
		<div class="mt-3 h-7 animate-pulse rounded bg-white/5 motion-reduce:animate-none"></div>
	{:else}
		<p class="mt-1 truncate text-xl font-semibold text-neutral-50 tabular-nums sm:text-2xl">
			{value}
		</p>
		<p class="mt-0.5 min-h-4 truncate text-xs tabular-nums">
			{#if delta !== null}
				<span
					class={good ? 'text-emerald-300' : delta === 0 ? 'text-neutral-400' : 'text-red-300'}
					data-testid="kpi-delta">{formatChange(delta)}</span
				>
				<span class="text-neutral-500">{compareLabel}</span>
			{:else if previous !== null}
				<span class="text-neutral-500">{t('analytics.no_previous')}</span>
			{/if}
		</p>
		{#if path}
			<svg
				viewBox="0 0 100 28"
				preserveAspectRatio="none"
				class="mt-2 h-7 w-full overflow-visible"
				aria-hidden="true"
			>
				<path
					d={path}
					fill="none"
					stroke={color}
					stroke-width="1.6"
					vector-effect="non-scaling-stroke"
					stroke-linejoin="round"
				/>
			</svg>
		{/if}
	{/if}
</div>
