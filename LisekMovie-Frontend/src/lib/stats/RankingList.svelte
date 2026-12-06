<!--
  Faza 35 — a ranking of titles with covers: place, picture, title and
  subtitle, time spent, plays and different viewers. Every row opens the
  title's details (`onselect`). `metric` picks the main number.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { imageUrl, type Ranked } from './api';
	import { KIND_ICONS, kindColor } from './colors';
	import { formatDuration, formatNumber, formatPercent } from './format';

	let {
		rows,
		onselect,
		metric = 'seconds',
		label
	}: {
		rows: Ranked[];
		onselect?: (row: Ranked) => void;
		metric?: 'seconds' | 'abandoned' | 'average';
		label: string;
	} = $props();

	let token = $state<string | null>(null);
	onMount(() => (token = getSessionCookieClientSide()));
	let broken = $state<string[]>([]);

	function main(row: Ranked): string {
		if (metric === 'abandoned') return formatPercent(row.abandoned / Math.max(1, row.sessions));
		if (metric === 'average') return formatDuration(row.seconds / Math.max(1, row.sessions));
		return formatDuration(row.seconds);
	}
</script>

<ol class="flex flex-col" aria-label={label}>
	{#each rows as row, i (`${row.kind}-${row.id}`)}
		{@const src = token ? imageUrl(row.image, token) : null}
		<li class="border-t border-white/5 first:border-t-0">
			<button
				type="button"
				class="group flex w-full items-center gap-3 py-2 text-left focus-visible:outline-2 focus-visible:outline-gold disabled:cursor-default"
				disabled={!onselect}
				onclick={() => onselect?.(row)}
				aria-label={t('analytics.open_details', {
					title: row.title ?? t('analytics.deleted_title')
				})}
			>
				<span class="w-5 shrink-0 text-right text-xs text-neutral-500 tabular-nums">{i + 1}</span>
				<span
					class="relative grid size-11 shrink-0 place-items-center overflow-hidden rounded bg-white/5"
					style:color={kindColor(row.kind)}
				>
					{#if src && !broken.includes(src)}
						<img
							{src}
							alt=""
							loading="lazy"
							decoding="async"
							class="size-full object-cover"
							onerror={() => (broken = [...broken, src])}
						/>
					{:else}
						<Icon name={KIND_ICONS[row.kind] ?? 'stack'} class="size-5" />
					{/if}
				</span>
				<span class="min-w-0 flex-1">
					<span class="block truncate text-sm text-neutral-100 group-hover:text-gold"
						>{row.title ?? t('analytics.deleted_title')}</span
					>
					<span class="block truncate text-xs text-neutral-500">
						{row.subtitle ? `${row.subtitle} · ` : ''}{t('analytics.plays_viewers', {
							plays: formatNumber(row.plays),
							users: formatNumber(row.users)
						})}
					</span>
				</span>
				<span class="shrink-0 text-right text-sm text-neutral-200 tabular-nums">{main(row)}</span>
			</button>
		</li>
	{/each}
</ol>
