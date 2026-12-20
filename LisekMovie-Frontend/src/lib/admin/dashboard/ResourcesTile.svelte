<!--
  Faza 43 — the server's resources, live: CPU (whole, per core, Lisek
  alone), memory and swap, network, GPUs, transcodes, the container's
  limits. Sparklines of the last 15 minutes.

  - The server samples in one loop and keeps the samples in memory; this
    tile asks only for the new ones (`since`), every few seconds, while the
    page is open.
  - No GPU (or none visible in a container) is a hint, not an error.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { formatBytes } from '$lib/stats/format';
	import Icon from '$lib/components/Icon.svelte';
	import Tile from './Tile.svelte';
	import type { Poll } from './poll.svelte';
	import type { Resources, Sample } from './api';
	import { rate, sparkline } from './format';

	let {
		poll,
		collapsed,
		ontoggle
	}: { poll: Poll<Resources>; collapsed: boolean; ontoggle: (id: string) => void } = $props();

	const data = $derived(poll.data);
	const samples = $derived(data?.samples ?? []);
	const last = $derived<Sample | null>(samples.at(-1) ?? null);
	const machine = $derived(data?.machine);
	const memoryTotal = $derived(machine?.memory_total ?? 0);
	const limit = $derived(machine?.cgroup ?? null);

	const W = 160;
	const H = 36;
	const pct = (used: number, total: number) => (total > 0 ? Math.round((used / total) * 100) : 0);
</script>

{#snippet spark(values: number[], max: number | undefined, label: string)}
	<svg
		viewBox="0 0 {W} {H}"
		class="h-9 w-full"
		role="img"
		aria-label={label}
		preserveAspectRatio="none"
	>
		<polyline
			points={sparkline(values, W, H, max)}
			fill="none"
			stroke="currentColor"
			stroke-width="1.5"
			vector-effect="non-scaling-stroke"
			class="text-gold"
		/>
	</svg>
{/snippet}

<Tile
	id="resources"
	title={t('dashboard.resources.title')}
	icon="cpu"
	loading={poll.loading && !data}
	error={poll.error}
	onretry={() => poll.retry()}
	{collapsed}
	{ontoggle}
>
	{#if machine && last}
		<div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
			<div class="min-w-0 rounded-xl bg-black/20 p-3" data-testid="cpu">
				<p class="flex items-baseline justify-between text-sm">
					<span class="flex items-center gap-1.5 text-neutral-300"
						><Icon name="cpu" class="size-4" />{t('dashboard.resources.cpu')}</span
					>
					<span class="text-lg font-semibold tabular-nums">{Math.round(last.cpu)}%</span>
				</p>
				{@render spark(
					samples.map((s) => s.cpu),
					100,
					t('dashboard.resources.cpu')
				)}
				<p class="text-xs text-neutral-500">
					{t('dashboard.resources.lisek', { n: Math.round(last.process_cpu) })}
					{#if last.load}
						· {t('dashboard.resources.load', {
							load: last.load.map((l) => l.toFixed(2)).join(' ')
						})}{/if}
				</p>
				<div
					class="mt-2 grid h-6 grid-cols-[repeat(auto-fill,minmax(6px,1fr))] items-end gap-0.5"
					aria-hidden="true"
				>
					{#each last.cores as c, i (i)}
						<div class="rounded-sm bg-gold/70" style:height="{Math.max(4, c)}%"></div>
					{/each}
				</div>
				<p class="mt-1 truncate text-xs text-neutral-500">
					{machine.cpu_brand} · {t('dashboard.resources.cores', {
						logical: machine.logical_cores,
						physical: machine.physical_cores ?? '?'
					})}
					{#if machine.sockets && machine.sockets > 1}
						· {t('dashboard.resources.sockets', { n: machine.sockets })}{/if}
					{#if machine.frequency_mhz}
						· {t('dashboard.unit.ghz', { n: (machine.frequency_mhz / 1000).toFixed(1) })}{/if}
				</p>
			</div>
			<div class="min-w-0 rounded-xl bg-black/20 p-3" data-testid="memory">
				<p class="flex items-baseline justify-between text-sm">
					<span class="flex items-center gap-1.5 text-neutral-300"
						><Icon name="memory" class="size-4" />{t('dashboard.resources.memory')}</span
					>
					<span class="text-lg font-semibold tabular-nums"
						>{pct(last.memory_used, memoryTotal)}%</span
					>
				</p>
				{@render spark(
					samples.map((s) => s.memory_used),
					memoryTotal,
					t('dashboard.resources.memory')
				)}
				<p class="text-xs text-neutral-500">
					{formatBytes(last.memory_used)} / {formatBytes(memoryTotal)} · {t(
						'dashboard.resources.available',
						{ size: formatBytes(last.memory_available) }
					)}
				</p>
				<p class="text-xs text-neutral-500">
					{t('dashboard.resources.lisek_memory', { size: formatBytes(last.process_memory) })}
					{#if machine.swap_total > 0}
						· {t('dashboard.resources.swap', {
							used: formatBytes(last.swap_used),
							total: formatBytes(machine.swap_total)
						})}{/if}
				</p>
				{#if limit?.memory_limit}
					<p class="mt-1 text-xs text-amber-300">
						{t('dashboard.resources.container_memory', {
							used: formatBytes(last.cgroup_memory ?? 0),
							limit: formatBytes(limit.memory_limit),
							pct: pct(last.cgroup_memory ?? 0, limit.memory_limit)
						})}
					</p>
				{/if}
				{#if limit?.cpus}
					<p class="text-xs text-amber-300">
						{t('dashboard.resources.container_cpu', { n: limit.cpus.toFixed(1) })}
					</p>
				{/if}
			</div>
			<div class="min-w-0 rounded-xl bg-black/20 p-3" data-testid="network">
				<p class="flex items-baseline justify-between text-sm">
					<span class="flex items-center gap-1.5 text-neutral-300"
						><Icon name="network" class="size-4" />{t('dashboard.resources.network')}</span
					>
				</p>
				{@render spark(
					samples.map((s) => s.net_tx + s.net_rx),
					undefined,
					t('dashboard.resources.network')
				)}
				<p class="text-xs text-neutral-500">
					{t('dashboard.resources.net_rates', { tx: rate(last.net_tx), rx: rate(last.net_rx) })}
				</p>
			</div>
			<div class="min-w-0 rounded-xl bg-black/20 p-3" data-testid="transcodes">
				<p class="flex items-baseline justify-between text-sm">
					<span class="flex items-center gap-1.5 text-neutral-300"
						><Icon name="film" class="size-4" />{t('dashboard.resources.transcodes')}</span
					>
					<span class="text-lg font-semibold tabular-nums"
						>{last.transcodes_hardware + last.transcodes_software}</span
					>
				</p>
				{@render spark(
					samples.map((s) => s.transcodes_hardware + s.transcodes_software),
					undefined,
					t('dashboard.resources.transcodes')
				)}
				<p class="text-xs text-neutral-500">
					{t('dashboard.resources.transcode_split', {
						hw: last.transcodes_hardware,
						sw: last.transcodes_software
					})}
				</p>
			</div>
		</div>
		<div class="mt-4" data-testid="gpus">
			<p class="mb-2 flex items-center gap-1.5 text-sm text-neutral-300">
				<Icon name="gpu" class="size-4" />{t('dashboard.resources.gpu')}
			</p>
			{#if last.gpus.length === 0}
				<p class="text-xs text-neutral-400">
					{t(`dashboard.resources.gpu_note.${machine.gpu_note ?? 'no_gpu'}`)}
				</p>
			{:else}
				<ul class="grid gap-2 sm:grid-cols-2">
					{#each last.gpus as g (g.index)}
						<li class="rounded-xl bg-black/20 p-3 text-xs text-neutral-400">
							<p class="truncate text-sm text-neutral-100">{g.name}</p>
							<p>
								{t('dashboard.resources.gpu_load', { n: g.utilization ?? '—' })}
								{#if g.encoder !== null && g.encoder !== undefined}
									· {t('dashboard.resources.gpu_encoder', { n: g.encoder })}{/if}
								{#if g.decoder !== null && g.decoder !== undefined}
									· {t('dashboard.resources.gpu_decoder', { n: g.decoder })}{/if}
							</p>
							<p>
								{#if g.memory_total}{t('dashboard.resources.vram', {
										used: formatBytes(g.memory_used ?? 0),
										total: formatBytes(g.memory_total)
									})}{/if}
								{#if g.temperature}
									· {t('dashboard.unit.celsius', { n: Math.round(g.temperature) })}{/if}
								{#if g.power_watts}
									· {t('dashboard.unit.watts', { n: Math.round(g.power_watts) })}{/if}
							</p>
						</li>
					{/each}
				</ul>
			{/if}
		</div>
		{#if machine.temperatures.length > 0}
			<p class="mt-3 truncate text-xs text-neutral-500">
				{machine.temperatures
					.slice(0, 4)
					.map((x) => `${x.label} ${t('dashboard.unit.celsius', { n: Math.round(x.celsius) })}`)
					.join(' · ')}
			</p>
		{/if}
	{:else if data}
		<p class="text-sm text-neutral-400">{t('dashboard.resources.warming_up')}</p>
	{/if}
</Tile>
