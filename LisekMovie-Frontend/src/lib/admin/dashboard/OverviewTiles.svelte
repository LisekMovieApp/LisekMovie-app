<!--
  Faza 43 — the smaller tiles, from one call (`/api/admin/dashboard/overview`,
  kept 15 s by the server):
  - "Ostatnio dodane" (with counts for 24 h and 7 days);
  - "Zadania" (scans, thumbnails, metadata refresh) with "Uruchom teraz";
  - "Szybkie statystyki" (today, 7 days, a small chart);
  - "Telewizja" (viewers per channel, what plays);
  - "Gry" (who plays, the daily set of Lisie Oko).
  Plus "Integracje" (metadata providers, Faza 34 logos; Faza 52: API keys and
  notification targets) from their own calls.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import { formatHours } from '$lib/stats/format';
	import { withWidth } from '$lib/media/api';
	import { avatarSrc } from '$lib/users/profile';
	import Icon from '$lib/components/Icon.svelte';
	import ProviderLogo from '$lib/components/ProviderLogo.svelte';
	import GameIcon from '$lib/games/GameIcon.svelte';
	import Tile from './Tile.svelte';
	import type { Poll } from './poll.svelte';
	import { errorKey, refreshMetadata, type Overview } from './api';
	import { fetchProviders, type ProviderConfig } from '$lib/admin/providers';
	import { cancelScan } from '$lib/admin/libraries';
	import { fetchNumbers, type Numbers } from '$lib/admin/notify/api';
	import { sparkline } from './format';

	let {
		poll,
		token,
		collapsed,
		ontoggle
	}: {
		poll: Poll<Overview>;
		token: string;
		collapsed: (id: string) => boolean;
		ontoggle: (id: string) => void;
	} = $props();

	const data = $derived(poll.data);
	let providers = $state<ProviderConfig[] | null>(null);
	let providersError = $state<string | null>(null);
	let refreshNote = $state('');
	/** Keys and targets; the tile shows its providers without them. */
	let numbers = $state<Numbers | null>(null);

	function loadProviders() {
		providersError = null;
		fetchNumbers(token)
			.then((n) => (numbers = n))
			.catch(() => {});
		fetchProviders(token)
			.then((p) => (providers = p))
			.catch((e) => (providersError = errorKey(e)));
	}
	onMount(loadProviders);

	/** Faza 51: scans asked to stop; they do at their next step. */
	let stopping = $state<string[]>([]);
	async function stopScan(id: string) {
		stopping = [...stopping, id];
		try {
			await cancelScan(token, id);
		} catch {
			// It ended meanwhile, or can be asked again.
			stopping = stopping.filter((s) => s !== id);
		}
	}

	async function refresh() {
		try {
			await refreshMetadata(token);
			refreshNote = t('dashboard.tasks.refresh_started');
			poll.retry();
		} catch (e) {
			refreshNote = t(errorKey(e));
		}
	}

	const busy = $derived(poll.loading && !data);
</script>

<Tile
	id="recent"
	title={t('dashboard.recent.title')}
	icon="plus"
	loading={busy}
	error={poll.error}
	onretry={() => poll.retry()}
	collapsed={collapsed('recent')}
	{ontoggle}
	badge={data
		? t('dashboard.recent.counts', {
				day: data.recently_added.last_day,
				week: data.recently_added.last_week
			})
		: null}
>
	{#if data}
		{#if data.recently_added.items.length === 0}
			<p class="text-sm text-neutral-400">{t('dashboard.recent.none')}</p>
		{:else}
			<ul class="grid grid-cols-4 gap-2 sm:grid-cols-6">
				{#each data.recently_added.items as item (item.id)}
					<li>
						<a
							href={resolve(`/media/${item.id}`)}
							class="group block"
							title={item.subtitle ? `${item.subtitle} · ${item.title}` : item.title}
						>
							<img
								src={avatarSrc(withWidth(item.image, 342), token) ?? ''}
								alt={item.title}
								loading="lazy"
								class="aspect-[2/3] w-full rounded-lg bg-white/5 object-cover ring-1 ring-white/10 group-hover:ring-gold"
								onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')}
							/>
						</a>
					</li>
				{/each}
			</ul>
		{/if}
	{/if}
</Tile>

<Tile
	id="tasks"
	title={t('dashboard.tasks.title')}
	icon="refresh"
	loading={busy}
	error={poll.error}
	onretry={() => poll.retry()}
	collapsed={collapsed('tasks')}
	{ontoggle}
>
	{#if data}
		{@const tasks = data.tasks}
		{@const scans =
			(tasks.scans as unknown as {
				id: string;
				status: string;
				phase: string;
				phase_done: number;
				phase_total: number;
			}[]) ?? []}
		<ul class="space-y-3 text-sm">
			<li>
				<p class="flex items-center gap-2">
					<Icon name="search" class="size-4 text-gold" />{t('dashboard.tasks.scans', {
						n: scans.length
					})}
				</p>
				{#each scans as s (s.id)}
					<div class="mt-1 h-1.5 overflow-hidden rounded-full bg-white/10">
						<div
							class="h-full bg-gold"
							style:width="{s.phase_total > 0 ? (s.phase_done / s.phase_total) * 100 : 5}%"
						></div>
					</div>
					<p class="flex items-center gap-2 text-xs text-neutral-500">
						<span>{t(`dashboard.tasks.phase.${s.phase}`)} · {s.phase_done}/{s.phase_total}</span>
						<!-- Faza 51: a scan can be stopped here too; what it saved stays. -->
						<button
							type="button"
							class="ml-auto underline hover:text-gold disabled:no-underline disabled:opacity-60"
							disabled={stopping.includes(s.id)}
							onclick={() => stopScan(s.id)}
							data-testid="cancel-scan"
							>{t(stopping.includes(s.id) ? 'admin.scan_cancelling' : 'admin.scan_cancel')}</button
						>
					</p>
				{/each}
			</li>
			<li>
				<p class="flex items-center gap-2">
					<Icon name="film" class="size-4 text-gold" />{t('dashboard.tasks.trickplay', {
						done: tasks.trickplay_done,
						total: tasks.trickplay_total
					})}
				</p>
				{#if tasks.trickplay_running}<p class="text-xs text-emerald-300">
						{t('dashboard.tasks.running')}
					</p>{/if}
			</li>
			<li class="flex flex-wrap items-center gap-2">
				<Icon name="download" class="size-4 text-gold" />
				<span
					>{tasks.metadata_refresh_running
						? t('dashboard.tasks.refresh_running')
						: tasks.metadata_refresh_next
							? t('dashboard.tasks.refresh_next', {
									time: new Date(tasks.metadata_refresh_next).toLocaleString()
								})
							: t('dashboard.tasks.refresh_idle')}</span
				>
				<button
					type="button"
					class="ml-auto rounded-lg border border-white/15 px-2.5 py-1 text-xs hover:border-gold hover:text-gold disabled:opacity-50"
					disabled={tasks.metadata_refresh_running}
					onclick={refresh}>{t('dashboard.tasks.run_now')}</button
				>
			</li>
			{#if refreshNote}<li class="text-xs text-emerald-300" role="status">{refreshNote}</li>{/if}
		</ul>
	{/if}
</Tile>

<Tile
	id="stats"
	title={t('dashboard.stats.title')}
	icon="activity"
	loading={busy}
	error={poll.error}
	onretry={() => poll.retry()}
	collapsed={collapsed('stats')}
	{ontoggle}
>
	{#snippet actions()}
		<a class="text-xs text-neutral-400 underline hover:text-gold" href={resolve('/admin/stats')}
			>{t('dashboard.stats.more')}</a
		>
	{/snippet}
	{#if data}
		{@const s = data.stats}
		<div class="grid grid-cols-2 gap-3 text-sm">
			<div class="rounded-xl bg-black/20 p-3">
				<p class="text-xs text-neutral-400">{t('dashboard.stats.today')}</p>
				<p class="text-lg font-semibold">{formatHours(s.today_seconds)}</p>
				<p class="text-xs text-neutral-500">
					{t('dashboard.stats.people', { users: s.today_users, sessions: s.today_sessions })}
				</p>
			</div>
			<div class="rounded-xl bg-black/20 p-3">
				<p class="text-xs text-neutral-400">{t('dashboard.stats.week')}</p>
				<p class="text-lg font-semibold">{formatHours(s.week_seconds)}</p>
				<p class="text-xs text-neutral-500">
					{t('dashboard.stats.people', { users: s.week_users, sessions: s.week_sessions })}
				</p>
			</div>
		</div>
		<svg
			viewBox="0 0 160 30"
			class="mt-3 h-8 w-full"
			preserveAspectRatio="none"
			role="img"
			aria-label={t('dashboard.stats.week')}
		>
			<polyline
				points={sparkline(
					s.week_days.map((d) => d.seconds),
					160,
					30
				)}
				fill="none"
				stroke="currentColor"
				stroke-width="1.5"
				vector-effect="non-scaling-stroke"
				class="text-gold"
			/>
		</svg>
	{/if}
</Tile>

<Tile
	id="tv"
	title={t('dashboard.tv.title')}
	icon="tv"
	loading={busy}
	error={poll.error}
	onretry={() => poll.retry()}
	collapsed={collapsed('tv')}
	{ontoggle}
>
	{#if data}
		{#if data.tv.length === 0}
			<p class="text-sm text-neutral-400">{t('dashboard.tv.none')}</p>
		{:else}
			<ul class="max-h-64 space-y-1.5 overflow-y-auto text-sm">
				{#each data.tv as c (c.id)}
					<li class="flex items-center gap-2">
						<span class="w-8 shrink-0 text-right text-xs text-neutral-500 tabular-nums"
							>{c.number}</span
						>
						<a
							class="min-w-0 flex-1 truncate hover:text-gold"
							href={resolve(`/admin/tv/channels/${c.id}`)}
							>{c.name}<span class="text-neutral-500">{c.now_title ? ` · ${c.now_title}` : ''}</span
							></a
						>
						<span
							class="inline-flex shrink-0 items-center gap-1 text-xs {c.viewers > 0
								? 'text-gold'
								: 'text-neutral-500'}"><Icon name="users" class="size-3.5" />{c.viewers}</span
						>
					</li>
				{/each}
			</ul>
		{/if}
	{/if}
</Tile>

<Tile
	id="games"
	title={t('dashboard.games.title')}
	icon="star"
	loading={busy}
	error={poll.error}
	onretry={() => poll.retry()}
	collapsed={collapsed('games')}
	{ontoggle}
>
	{#snippet actions()}
		<a class="text-xs text-neutral-400 underline hover:text-gold" href={resolve('/admin/games')}
			>{t('dashboard.games.panel')}</a
		>
	{/snippet}
	{#if data}
		<p class="text-sm text-neutral-300">
			{t('dashboard.games.today', { n: data.games.runs_today })} · {data.games.daily_ready
				? t('dashboard.games.daily_ready')
				: t('dashboard.games.daily_missing')}
		</p>
		{#if data.games.playing.length > 0}
			<ul class="mt-2 space-y-1 text-sm">
				{#each data.games.playing as p (p.user_id)}
					<li class="flex items-center gap-2">
						<GameIcon name="controller" class="size-4 text-gold" />{t('dashboard.games.playing', {
							name: p.username,
							game: p.game_key
						})}
					</li>
				{/each}
			</ul>
		{:else}
			<p class="mt-2 text-xs text-neutral-500">{t('dashboard.games.nobody')}</p>
		{/if}
	{/if}
</Tile>

<Tile
	id="integrations"
	title={t('dashboard.integrations.title')}
	icon="globe"
	loading={providers === null && !providersError}
	error={providersError}
	onretry={loadProviders}
	collapsed={collapsed('integrations')}
	{ontoggle}
>
	{#if numbers}
		<dl class="mb-3 grid grid-cols-2 gap-2 text-xs sm:grid-cols-4" data-testid="integration-numbers">
			<div class="rounded-lg bg-black/20 p-2"><dt class="text-neutral-400">{t('dashboard.integrations.keys')}</dt><dd class="text-lg text-neutral-100"><a class="hover:text-gold" href={resolve('/admin/api')}>{numbers.api_keys}</a></dd></div>
			<div class="rounded-lg bg-black/20 p-2"><dt class="text-neutral-400">{t('dashboard.integrations.targets')}</dt><dd class="text-lg text-neutral-100"><a class="hover:text-gold" href={resolve('/admin/notifications')}>{numbers.targets_active}</a></dd></div>
			<div class="rounded-lg bg-black/20 p-2"><dt class="text-neutral-400">{t('dashboard.integrations.sent')}</dt><dd class="text-lg text-neutral-100">{numbers.sent_24h}</dd></div>
			<div class="rounded-lg bg-black/20 p-2"><dt class="text-neutral-400">{t('dashboard.integrations.failed')}</dt><dd class="text-lg {numbers.failed_24h > 0 ? 'text-red-300' : 'text-neutral-100'}">{numbers.failed_24h}</dd></div>
		</dl>
		{#if numbers.targets_paused > 0}
			<p class="mb-3 flex items-center gap-2 text-sm text-red-300"><Icon name="bell_off" class="size-4" />{t('dashboard.integrations.paused', { n: numbers.targets_paused })}</p>
		{/if}
	{/if}
	{#if providers}
		<h3 class="mb-2 text-xs text-neutral-400">{t('dashboard.integrations.providers')}</h3>
		<ul class="grid grid-cols-2 gap-2 sm:grid-cols-3">
			{#each providers as p (p.provider_key)}
				<li class="flex flex-col items-start gap-1 rounded-lg bg-black/20 p-2 text-xs">
					<ProviderLogo
						provider={p.provider_key}
						name={p.display_name}
						size="sm"
						class="max-w-full"
						disabled={!p.enabled}
					/>
					<span class="max-w-full min-w-0">
						<span class="block truncate text-neutral-200">{p.display_name}</span>
						<span
							class={!p.enabled
								? 'text-neutral-500'
								: p.is_configured
									? 'text-emerald-300'
									: 'text-amber-300'}
						>
							{!p.enabled
								? t('dashboard.integrations.off')
								: p.is_configured
									? t('dashboard.integrations.ready')
									: t('dashboard.integrations.no_key')}
						</span>
					</span>
				</li>
			{/each}
		</ul>
		<p class="mt-2 text-xs text-neutral-500">{t('dashboard.integrations.note')}</p>
	{/if}
</Tile>
