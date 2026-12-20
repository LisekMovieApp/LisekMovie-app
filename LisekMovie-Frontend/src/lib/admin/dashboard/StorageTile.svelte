<!--
  Faza 43 — "Dyski i biblioteki": every disk with how full it is (yellow
  from `disk_warn` %, red from `disk_critical` %), what of Lisek lives
  there (libraries, configuration, picture cache, thumbnails, transcodes,
  logs), folders that do not answer, and each library's size and last scan
  with "Skanuj".
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { formatBytes, formatDuration } from '$lib/stats/format';
	import Icon from '$lib/components/Icon.svelte';
	import Tile from './Tile.svelte';
	import type { Poll } from './poll.svelte';
	import { errorKey, scanLibrary, type StorageResponse } from './api';
	import { diskLevel } from './format';

	let {
		poll,
		token,
		warn = 85,
		critical = 95,
		collapsed,
		ontoggle
	}: {
		poll: Poll<StorageResponse>;
		token: string;
		warn?: number;
		critical?: number;
		collapsed: boolean;
		ontoggle: (id: string) => void;
	} = $props();

	let scanning = $state<Record<string, string>>({});
	const data = $derived(poll.data);
	const colors = { ok: 'bg-gold', warn: 'bg-amber-400', critical: 'bg-red-500' } as const;

	async function scan(id: string) {
		scanning = { ...scanning, [id]: t('dashboard.storage.scan_started') };
		try {
			await scanLibrary(token, id);
		} catch (e) {
			scanning = { ...scanning, [id]: t(errorKey(e)) };
		}
	}
</script>

<Tile
	id="storage"
	title={t('dashboard.storage.title')}
	icon="drive"
	loading={poll.loading && !data}
	error={poll.error}
	onretry={() => poll.retry()}
	{collapsed}
	{ontoggle}
>
	{#if data}
		{#if data.in_container}
			<p class="mb-2 text-xs text-neutral-400">{t('dashboard.storage.container_view')}</p>
		{/if}
		<ul class="space-y-3" data-testid="disks">
			{#each data.disks as d (d.mount_point)}
				{@const level = diskLevel(d.total, d.available, warn, critical)}
				{@const used = d.total > 0 ? ((d.total - d.available) / d.total) * 100 : 0}
				<li class="text-sm">
					<p class="flex items-baseline gap-2">
						<span class="min-w-0 truncate font-mono text-neutral-100">{d.mount_point}</span>
						<span class="text-xs text-neutral-500"
							>{d.file_system}{d.kind !== 'unknown' ? ` · ${d.kind.toUpperCase()}` : ''}</span
						>
						<span
							class="ml-auto shrink-0 text-xs tabular-nums {level === 'ok'
								? 'text-neutral-300'
								: level === 'warn'
									? 'text-amber-300'
									: 'text-red-300'}"
						>
							{t('dashboard.storage.free', {
								free: formatBytes(d.available),
								total: formatBytes(d.total)
							})}
						</span>
					</p>
					<div
						class="mt-1 h-2 overflow-hidden rounded-full bg-white/10"
						role="meter"
						aria-valuenow={Math.round(used)}
						aria-valuemin={0}
						aria-valuemax={100}
						aria-label={d.mount_point}
					>
						<div class="h-full rounded-full {colors[level]}" style:width="{used}%"></div>
					</div>
					{#if level !== 'ok'}
						<p
							class="mt-1 flex items-center gap-1 text-xs {level === 'warn'
								? 'text-amber-300'
								: 'text-red-300'}"
						>
							<Icon name="alert" class="size-3.5" />{t(`dashboard.storage.${level}`)}
						</p>
					{/if}
					{#if d.uses.length > 0}
						<p class="mt-1 flex flex-wrap gap-1">
							{#each d.uses as u (u.kind + u.path)}
								<span
									class="rounded bg-white/5 px-1.5 py-0.5 text-xs {u.reachable
										? 'text-neutral-300'
										: 'text-red-300'}"
									title={u.path}
								>
									{u.kind === 'library' ? u.name : t(`dashboard.storage.use.${u.kind}`)}{u.reachable
										? ''
										: ` · ${t('dashboard.storage.unreachable')}`}
								</span>
							{/each}
						</p>
					{/if}
				</li>
			{/each}
		</ul>
		{#if data.elsewhere.length > 0}
			<p class="mt-3 text-xs text-neutral-400">
				{t('dashboard.storage.elsewhere')}: {data.elsewhere
					.map(
						(u) =>
							(u.kind === 'library' ? u.name : t(`dashboard.storage.use.${u.kind}`)) +
							(u.reachable ? '' : ` (${t('dashboard.storage.unreachable')})`)
					)
					.join(', ')}
			</p>
		{/if}
		<h3 class="mt-5 mb-2 text-sm font-semibold text-neutral-200">
			{t('dashboard.storage.libraries')}
		</h3>
		<ul class="divide-y divide-white/5" data-testid="libraries">
			{#each data.libraries as l (l.id)}
				<li class="flex items-center gap-3 py-2 text-sm">
					<div class="min-w-0 flex-1">
						<p class="truncate text-neutral-100">{l.name}</p>
						<p class="truncate text-xs text-neutral-500">
							{t('dashboard.storage.items', { n: l.items })}{l.bytes > 0
								? ` · ${formatBytes(l.bytes)}`
								: ''}{l.seconds > 0 ? ` · ${formatDuration(l.seconds)}` : ''}
							· {l.scan_finished_at
								? t('dashboard.storage.scanned', {
										time: new Date(l.scan_finished_at).toLocaleString(),
										status: t(`dashboard.storage.scan_status.${l.scan_status ?? 'unknown'}`)
									})
								: l.scan_status
									? t(`dashboard.storage.scan_status.${l.scan_status}`)
									: t('dashboard.storage.never_scanned')}
						</p>
						{#if scanning[l.id]}<p class="text-xs text-emerald-300" role="status">
								{scanning[l.id]}
							</p>{/if}
					</div>
					<button
						type="button"
						class="inline-flex shrink-0 items-center gap-1 rounded-lg border border-white/15 px-2.5 py-1.5 text-xs text-neutral-200 hover:border-gold hover:text-gold"
						onclick={() => scan(l.id)}
					>
						<Icon name="refresh" class="size-3.5" />{t('dashboard.storage.scan')}
					</button>
				</li>
			{/each}
		</ul>
	{/if}
</Tile>
