<!--
  Faza 41: the cache of smaller picture copies (`?w=` posters, backdrops,
  covers) on "Sprzęt i Transkodowanie": its size against the limit, how
  often copies were served from it, and a button that empties it (copies
  are made again when needed).
-->
<script lang="ts">
	import Icon from '$lib/components/Icon.svelte';
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { api } from '$lib/playback/api';
	import { formatBytes, formatNumber } from '$lib/stats/format';
	import { showToast } from '$lib/toast/toast.svelte';
	import type { components } from '$lib/api/schema';

	type Usage = components['schemas']['CacheUsage'];

	let token = '';
	let usage = $state<Usage | null>(null);
	let busy = $state(false);

	async function load() {
		try {
			usage = await api<Usage>(token, '/api/admin/images/cache');
		} catch {
			usage = null;
		}
	}

	async function clear() {
		busy = true;
		try {
			await api(token, '/api/admin/images/cache', 'DELETE');
			showToast('success', () => t('image_cache.cleared'));
			await load();
		} catch {
			showToast('error', () => t('image_cache.clear_failed'));
		} finally {
			busy = false;
		}
	}

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void load();
	});

	const served = $derived(usage ? usage.hits + usage.misses : 0);
</script>

<section class="mb-10" aria-labelledby="image-cache-title" data-testid="image-cache">
	<h2 id="image-cache-title" class="mb-1 text-2xl">{t('image_cache.title')}</h2>
	<p class="mb-4 text-sm text-neutral-400">{t('image_cache.hint')}</p>
	{#if usage}
		<dl class="grid grid-cols-2 gap-3 sm:grid-cols-4">
			<div class="rounded-xl bg-white/[0.04] p-3 ring-1 ring-white/10">
				<dt class="text-xs text-neutral-400">{t('image_cache.size')}</dt>
				<dd class="mt-1 text-lg tabular-nums" data-testid="image-cache-size">
					{t('image_cache.of_limit', {
						size: formatBytes(usage.bytes),
						limit: formatBytes(usage.limit_bytes)
					})}
				</dd>
			</div>
			<div class="rounded-xl bg-white/[0.04] p-3 ring-1 ring-white/10">
				<dt class="text-xs text-neutral-400">{t('image_cache.files')}</dt>
				<dd class="mt-1 text-lg tabular-nums">{formatNumber(usage.files)}</dd>
			</div>
			<div class="rounded-xl bg-white/[0.04] p-3 ring-1 ring-white/10">
				<dt class="text-xs text-neutral-400">{t('image_cache.hit_rate')}</dt>
				<dd class="mt-1 text-lg tabular-nums">
					{served ? `${Math.round((usage.hits / served) * 100)}%` : '–'}
				</dd>
			</div>
			<div class="rounded-xl bg-white/[0.04] p-3 ring-1 ring-white/10">
				<dt class="text-xs text-neutral-400">{t('image_cache.made')}</dt>
				<dd class="mt-1 text-lg tabular-nums">{formatNumber(usage.generated)}</dd>
			</div>
		</dl>
		<p class="mt-3 text-xs text-neutral-400">
			{t('image_cache.details', {
				steps: usage.steps.join(', '),
				format: usage.webp ? t('image_cache.webp_on') : t('image_cache.webp_off')
			})}
		</p>
		<button
			type="button"
			class="mt-4 inline-flex items-center gap-2 rounded-full bg-white/10 px-4 py-2 text-sm ring-1 ring-white/15 hover:bg-white/15 disabled:opacity-50"
			onclick={clear}
			disabled={busy}
			data-testid="image-cache-clear"
		>
			<Icon name="trash" class="size-4" />{t('image_cache.clear')}
		</button>
	{:else}
		<p class="text-sm text-neutral-400">{t('common.loading')}</p>
	{/if}
</section>
