<!--
  Faza 35 — sessions (newest first): when, who (avatar), what, on what,
  how long, and how it ended — finished, still going, or abandoned at
  a point (the bar shows where).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import type { components } from '$lib/api/schema';
	import Avatar from '$lib/components/Avatar.svelte';
	import { avatarUrl } from './api';
	import { kindColor } from './colors';
	import { formatDateTime, formatDuration, formatPercent } from './format';
	import {
		browserLabel,
		deviceLabel,
		kindLabel,
		methodLabel,
		outcomeLabel,
		platformLabel
	} from './labels';

	type ItemSession = components['schemas']['ItemSession'];

	let {
		rows,
		token,
		onuser,
		compact = false
	}: {
		rows: ItemSession[];
		token: string;
		onuser?: (id: string) => void;
		compact?: boolean;
	} = $props();

	const tone: Record<string, string> = {
		completed: 'bg-emerald-500/15 text-emerald-300 ring-emerald-400/30',
		watching: 'bg-sky-500/15 text-sky-300 ring-sky-400/30',
		abandoned: 'bg-amber-500/15 text-amber-300 ring-amber-400/30'
	};
	const progress = (r: ItemSession) =>
		r.duration_seconds > 0 ? Math.min(1, r.position_seconds / r.duration_seconds) : null;
	const video = (kind: string) => kind === 'movie' || kind === 'episode' || kind === 'concert';
</script>

<div class="overflow-x-auto">
	<table class="w-full text-left text-sm {compact ? 'min-w-[32rem]' : 'min-w-[48rem]'}">
		<thead class="text-xs text-neutral-400">
			<tr>
				<th class="py-2 pr-3 font-normal">{t('analytics.col.started')}</th>
				<th class="py-2 pr-3 font-normal">{t('analytics.col.user')}</th>
				<th class="py-2 pr-3 font-normal">{t('analytics.col.title')}</th>
				{#if !compact}<th class="py-2 pr-3 font-normal">{t('analytics.col.device')}</th>{/if}
				<th class="py-2 pr-3 text-right font-normal">{t('analytics.col.time')}</th>
				<th class="w-40 py-2 font-normal">{t('analytics.col.outcome')}</th>
			</tr>
		</thead>
		<tbody>
			{#each rows as row (row.id)}
				{@const p = progress(row)}
				<tr class="border-t border-white/5 align-top">
					<td class="py-2 pr-3 whitespace-nowrap text-neutral-400"
						>{formatDateTime(row.started_at)}</td
					>
					<td class="py-2 pr-3">
						<button
							type="button"
							class="flex items-center gap-2 hover:text-gold focus-visible:outline-2 focus-visible:outline-gold"
							onclick={() => onuser?.(row.user_id)}
						>
							<Avatar
								username={row.username}
								url={avatarUrl(row.user_id, row.avatar_version, token)}
								class="size-6 text-xs"
							/>
							<span class="truncate">{row.username}</span>
						</button>
					</td>
					<td class="max-w-64 py-2 pr-3">
						<span class="block truncate">{row.title ?? t('analytics.deleted_title')}</span>
						<span class="block truncate text-xs" style:color={kindColor(row.kind)}
							>{kindLabel(row.kind)}{row.subtitle ? ` · ${row.subtitle}` : ''}</span
						>
					</td>
					{#if !compact}
						<td class="py-2 pr-3 whitespace-nowrap text-neutral-300">
							{platformLabel(row.platform)}
							<span class="block text-xs text-neutral-500"
								>{deviceLabel(row.device_type)}{row.browser
									? ` · ${browserLabel(row.browser)}`
									: ''}{video(row.kind) ? ` · ${methodLabel(row.play_method)}` : ''}</span
							>
						</td>
					{/if}
					<td class="py-2 pr-3 text-right whitespace-nowrap tabular-nums"
						>{formatDuration(row.active_seconds)}</td
					>
					<td class="py-2">
						<span class="flex items-center justify-between gap-2">
							<span
								class="rounded-full px-2 py-0.5 text-xs ring-1 {tone[row.outcome] ??
									'bg-white/10 ring-white/20'}">{outcomeLabel(row.outcome)}</span
							>
							{#if p !== null}<span class="text-xs text-neutral-400 tabular-nums"
									>{formatPercent(p)}</span
								>{/if}
						</span>
						{#if p !== null}
							<span
								class="relative mt-1.5 block h-1.5 rounded-full bg-white/10"
								role="presentation"
							>
								<span
									class="absolute inset-y-0 left-0 rounded-full {row.outcome === 'abandoned'
										? 'bg-amber-400'
										: 'bg-gold'}"
									style:width="{p * 100}%"
								></span>
							</span>
						{/if}
					</td>
				</tr>
			{/each}
		</tbody>
	</table>
</div>
