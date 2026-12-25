<!-- Faza 52 — requests of one key per day, two weeks back, as bars. -->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { fetchKeyUsage, type UsageDay } from '$lib/admin/apiKeys';

	let { token, id }: { token: string; id: string } = $props();

	let days = $state<UsageDay[] | null>(null);
	let failed = $state(false);

	$effect(() => {
		const key = id;
		fetchKeyUsage(token, key)
			.then((d) => key === id && (days = d))
			.catch(() => key === id && (failed = true));
	});

	const top = $derived(Math.max(1, ...(days ?? []).map((d) => d.requests)));
	const label = (day: string) => new Date(`${day}T12:00:00`).toLocaleDateString(undefined, { day: 'numeric', month: 'numeric' });
</script>

{#if failed}
	<p class="text-sm text-red-400">{t('admin.load_failed')}</p>
{:else if days === null}
	<p class="text-sm text-neutral-400">{t('admin.loading')}</p>
{:else}
	<ol class="flex h-24 items-end gap-1" aria-label={t('api_keys.usage_days')}>
		{#each days as d (d.day)}
			<li
				class="flex h-full min-w-0 flex-1 flex-col items-center justify-end gap-1"
				title={t('api_keys.usage_day', { day: label(d.day), requests: d.requests, errors: d.errors })}
			>
				<span class="sr-only">{t('api_keys.usage_day', { day: label(d.day), requests: d.requests, errors: d.errors })}</span>
				<span
					class="w-full rounded-t {d.requests === 0 ? 'bg-white/10' : d.errors * 2 > d.requests ? 'bg-red-400/80' : 'bg-gold/80'}"
					style="height: {Math.max(2, (d.requests / top) * 72)}px"
				></span>
				<span class="text-[0.6rem] text-neutral-500" aria-hidden="true">{label(d.day)}</span>
			</li>
		{/each}
	</ol>
{/if}
