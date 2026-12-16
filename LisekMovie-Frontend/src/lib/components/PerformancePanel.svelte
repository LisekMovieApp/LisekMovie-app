<!--
  Faza 41: "Wydajność" on "Sprzęt i Transkodowanie": requests since the
  server started and their average time, transcoding sessions on hardware
  and on the processor, the database connections in use, the picture
  cache's hits (from `GET /api/admin/metrics`). Refreshed every 15 s.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { api } from '$lib/playback/api';
	import { formatNumber } from '$lib/stats/format';
	import type { components } from '$lib/api/schema';

	type Metrics = components['schemas']['Metrics'];

	let metrics = $state<Metrics | null>(null);

	onMount(() => {
		const token = getSessionCookieClientSide() ?? '';
		const load = () =>
			api<Metrics>(token, '/api/admin/metrics')
				.then((m) => (metrics = m))
				.catch(() => {});
		void load();
		const timer = setInterval(load, 15_000);
		return () => clearInterval(timer);
	});

	const hitRate = $derived.by(() => {
		const c = metrics?.image_cache;
		const all = c ? c.hits + c.misses : 0;
		return c && all ? `${Math.round((c.hits / all) * 100)}%` : '–';
	});
</script>

<section class="mb-10" aria-labelledby="perf-title" data-testid="performance">
	<h2 id="perf-title" class="mb-1 text-2xl">{t('performance.title')}</h2>
	<p class="mb-4 text-sm text-neutral-400">{t('performance.hint')}</p>
	{#if metrics}
		<dl class="grid grid-cols-2 gap-3 sm:grid-cols-4">
			<div class="rounded-xl bg-white/[0.04] p-3 ring-1 ring-white/10">
				<dt class="text-xs text-neutral-400">{t('performance.requests')}</dt>
				<dd class="mt-1 text-lg tabular-nums">{formatNumber(metrics.requests)}</dd>
				<dd class="text-xs text-neutral-400">
					{t('performance.average', { ms: formatNumber(metrics.average_ms, 1) })}
				</dd>
			</div>
			<div class="rounded-xl bg-white/[0.04] p-3 ring-1 ring-white/10">
				<dt class="text-xs text-neutral-400">{t('performance.transcodes')}</dt>
				<dd class="mt-1 text-lg tabular-nums" data-testid="perf-transcodes">
					{formatNumber(metrics.transcodes.active)}
				</dd>
				<dd class="text-xs text-neutral-400">
					{t('performance.transcodes_split', {
						hardware: formatNumber(metrics.transcodes.hardware),
						cpu: formatNumber(metrics.transcodes.cpu)
					})}
				</dd>
			</div>
			<div class="rounded-xl bg-white/[0.04] p-3 ring-1 ring-white/10">
				<dt class="text-xs text-neutral-400">{t('performance.database')}</dt>
				<dd class="mt-1 text-lg tabular-nums">
					{t('performance.of', {
						used: formatNumber(metrics.database.in_use),
						max: formatNumber(metrics.database.max_connections)
					})}
				</dd>
				<dd class="text-xs text-neutral-400">
					{t('performance.open', { open: formatNumber(metrics.database.open) })}
				</dd>
			</div>
			<div class="rounded-xl bg-white/[0.04] p-3 ring-1 ring-white/10">
				<dt class="text-xs text-neutral-400">{t('performance.images')}</dt>
				<dd class="mt-1 text-lg tabular-nums">{hitRate}</dd>
				<dd class="text-xs text-neutral-400">
					{t('performance.not_modified', {
						count: formatNumber(metrics.image_cache.not_modified)
					})}
				</dd>
			</div>
		</dl>
		{#if metrics.slow_requests || metrics.server_errors}
			<p class="mt-3 text-xs text-neutral-400">
				{t('performance.slow', {
					slow: formatNumber(metrics.slow_requests),
					errors: formatNumber(metrics.server_errors)
				})}
			</p>
		{/if}
	{:else}
		<p class="text-sm text-neutral-400">{t('common.loading')}</p>
	{/if}
</section>
