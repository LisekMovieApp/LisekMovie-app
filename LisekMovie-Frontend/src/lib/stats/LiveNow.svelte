<!--
  Faza 35 — who is watching, listening or reading right now: avatar,
  title, device and progress. Refreshed every 5 seconds while the tab is
  visible (the page has no push channel for this yet).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Avatar from '$lib/components/Avatar.svelte';
	import Icon from '$lib/components/Icon.svelte';
	import StatsCard from './StatsCard.svelte';
	import { avatarUrl, fetchLive, imageUrl, type LiveRow } from './api';
	import { KIND_ICONS, kindColor } from './colors';
	import { formatDuration } from './format';
	import { browserLabel, deviceLabel, kindLabel, methodLabel, platformLabel } from './labels';
	import { appIcon, clientName } from '$lib/devices/labels';
	import { errorKey } from './loader.svelte';

	let { token, onuser }: { token: string; onuser?: (id: string) => void } = $props();

	let rows = $state<LiveRow[]>([]);
	let loaded = $state(false);
	let error = $state<string | null>(null);

	async function refresh() {
		if (!token || document.visibilityState === 'hidden') return;
		try {
			rows = await fetchLive(token);
			error = null;
		} catch (e) {
			error = errorKey(e);
		} finally {
			loaded = true;
		}
	}

	onMount(() => {
		void refresh();
		const timer = setInterval(refresh, 5000);
		const onvisible = () => document.visibilityState === 'visible' && void refresh();
		document.addEventListener('visibilitychange', onvisible);
		return () => {
			clearInterval(timer);
			document.removeEventListener('visibilitychange', onvisible);
		};
	});

	const progress = (r: LiveRow) =>
		r.duration_seconds > 0 ? Math.min(1, r.position_seconds / r.duration_seconds) : null;
</script>

<StatsCard
	title={t('analytics.live_title')}
	subtitle={t('analytics.live_hint')}
	loading={!loaded}
	{error}
	onretry={refresh}
	empty={loaded && rows.length === 0}
	emptyText={t('analytics.live_empty')}
	skeleton="list"
>
	{#snippet actions()}
		<span class="flex items-center gap-1.5 text-xs text-emerald-300"
			><span class="size-2 animate-pulse rounded-full bg-emerald-400 motion-reduce:animate-none"
			></span>{t('analytics.live_count', { count: rows.length })}</span
		>
	{/snippet}
	<ul class="flex flex-col gap-3" aria-live="polite">
		{#each rows as row (row.session_id)}
			{@const p = progress(row)}
			{@const cover = imageUrl(row.image, token)}
			<li class="flex items-center gap-3">
				<button
					type="button"
					class="shrink-0 rounded-full focus-visible:outline-2 focus-visible:outline-gold"
					aria-label={t('analytics.open_user', { name: row.username })}
					onclick={() => onuser?.(row.user_id)}
				>
					<Avatar
						username={row.username}
						url={avatarUrl(row.user_id, row.avatar_version, token)}
						class="size-9 text-sm"
					/>
				</button>
				<span
					class="grid size-10 shrink-0 place-items-center overflow-hidden rounded bg-white/5"
					style:color={kindColor(row.kind)}
				>
					{#if cover}<img
							src={cover}
							alt=""
							class="size-full object-cover"
							loading="lazy"
						/>{:else}<Icon name={KIND_ICONS[row.kind] ?? 'play'} class="size-5" />{/if}
				</span>
				<span class="min-w-0 flex-1">
					<span class="block truncate text-sm text-neutral-100"
						>{row.title ?? t('analytics.deleted_title')}</span
					>
					<span class="block truncate text-xs text-neutral-500">
						<Icon name={appIcon(row.app)} class="-mt-0.5 mr-0.5 inline size-3.5 text-neutral-400" />{clientName(
							row.app,
							row.platform
						)}{row.device_name ? ` · ${row.device_name}` : ''} · {row.username} · {kindLabel(row.kind)} · {platformLabel(row.platform)} · {deviceLabel(
							row.device_type
						)}{row.browser ? ` · ${browserLabel(row.browser)}` : ''}{row.kind === 'movie' ||
						row.kind === 'episode' ||
						row.kind === 'concert'
							? ` · ${methodLabel(row.play_method)}`
							: ''}
					</span>
					{#if p !== null}
						<span
							class="mt-1 block h-1 overflow-hidden rounded-full bg-white/10"
							role="progressbar"
							aria-valuemin="0"
							aria-valuemax="100"
							aria-valuenow={Math.round(p * 100)}
							aria-label={t('analytics.progress')}
						>
							<span
								class="block h-full rounded-full"
								style:width="{p * 100}%"
								style:background={kindColor(row.kind)}
							></span>
						</span>
					{/if}
				</span>
				<span class="shrink-0 text-xs text-neutral-400 tabular-nums"
					>{formatDuration(row.active_seconds)}</span
				>
			</li>
		{/each}
	</ul>
</StatsCard>
