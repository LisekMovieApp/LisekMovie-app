<!--
  Faza 52 — the log of deliveries: every event for every target, how it went,
  with "send again" and "delete". The server keeps no address or token in it.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { deleteDelivery, fetchDeliveries, retryDelivery, type Delivery, type Target } from './api';

	let { token, targets }: { token: string; targets: Target[] } = $props();

	const STATUSES = ['waiting', 'sending', 'sent', 'failed', 'skipped'] as const;
	const TONE: Record<Delivery['status'], string> = { waiting: 'text-amber-300', sending: 'text-amber-300', sent: 'text-emerald-300', failed: 'text-red-300', skipped: 'text-neutral-400' };

	let rows = $state<Delivery[]>([]);
	let next = $state<string | null>(null);
	let target = $state('');
	let status = $state('');
	let loading = $state(true);
	let failed = $state(false);
	let busy = $state<string | null>(null);

	export async function load(more = false) {
		loading = !more;
		failed = false;
		const asked = { target, status };
		try {
			const page = await fetchDeliveries(token, { ...asked, cursor: more ? (next ?? '') : '' });
			if (asked.target !== target || asked.status !== status) return;
			rows = more ? [...rows, ...page.deliveries] : page.deliveries;
			next = page.next_cursor;
		} catch {
			failed = true;
		} finally {
			loading = false;
		}
	}

	onMount(() => void load());

	async function act(row: Delivery, what: 'retry' | 'delete') {
		busy = row.id;
		try {
			if (what === 'retry') await retryDelivery(token, row.id);
			else await deleteDelivery(token, row.id);
			await load();
		} catch {
			failed = true;
		} finally {
			busy = null;
		}
	}

	const when = (iso: string) => new Date(iso).toLocaleString(undefined, { dateStyle: 'short', timeStyle: 'medium' });
	const known = ['timeout', 'blocked_address', 'connection_failed', 'invalid_url', 'expired', 'queue_full', 'event_gone', 'secret_unreadable'];
	const reason = (e: string) => (known.includes(e) ? t(`notify.reason.${e}`) : e);
	const select = 'rounded-md border border-neutral-700 bg-black py-1.5 pr-8 pl-2 text-sm text-neutral-100 focus:border-gold';
	const button = 'rounded-md border border-neutral-700 px-2 py-1 text-xs whitespace-nowrap text-neutral-200 hover:border-gold-dim disabled:opacity-50';
</script>

<div class="mb-3 flex flex-wrap items-center gap-2">
	<select class={select} aria-label={t('notify.log.target')} bind:value={target} onchange={() => load()}>
		<option value="">{t('notify.log.all_targets')}</option>
		{#each targets as one (one.id)}<option value={one.id}>{one.name}</option>{/each}
	</select>
	<select class={select} aria-label={t('notify.log.status')} bind:value={status} onchange={() => load()}>
		<option value="">{t('notify.log.all_statuses')}</option>
		{#each STATUSES as s (s)}<option value={s}>{t(`notify.status.${s}`)}</option>{/each}
	</select>
	<button type="button" class={button} onclick={() => load()}>{t('notify.log.refresh')}</button>
</div>
{#if failed}<p role="alert" class="mb-2 text-sm text-red-400">{t('notify.failed')}</p>{/if}
{#if loading}
	<p class="text-sm text-neutral-400">{t('admin.loading')}</p>
{:else if rows.length === 0}
	<p class="text-sm text-neutral-400">{t('notify.log.none')}</p>
{:else}
	<div class="overflow-x-auto rounded-lg ring-1 ring-white/10">
		<table class="w-full text-left text-sm" data-testid="deliveries">
			<thead class="bg-white/5 text-neutral-300">
				<tr>
					<th class="p-2 font-medium">{t('notify.log.when')}</th>
					<th class="p-2 font-medium">{t('notify.log.target')}</th>
					<th class="p-2 font-medium">{t('notify.log.event')}</th>
					<th class="p-2 font-medium">{t('notify.log.status')}</th>
					<th class="p-2"><span class="sr-only">{t('api_keys.col_actions')}</span></th>
				</tr>
			</thead>
			<tbody>
				{#each rows as row (row.id)}
					<tr class="border-t border-white/5 align-top">
						<td class="p-2 text-xs whitespace-nowrap text-neutral-400">{when(row.created_at)}</td>
						<td class="p-2 text-neutral-200">{row.target}</td>
						<td class="p-2 text-neutral-300">{row.title || t(`notify.event.${row.event_type}`)}</td>
						<td class="p-2">
							<span class={TONE[row.status]}>{t(`notify.status.${row.status}`)}</span>
							<span class="block text-xs text-neutral-500">
								{t('notify.log.attempts', { count: row.attempts })}{row.response_code ? ` · ${row.response_code}` : ''}{row.status === 'waiting' && row.attempts > 0 ? ` · ${t('notify.log.again', { time: when(row.next_attempt_at) })}` : ''}
							</span>
							{#if row.error}<span class="block max-w-72 text-xs break-words text-neutral-400">{reason(row.error)}</span>{/if}
						</td>
						<td class="p-2">
							<div class="flex justify-end gap-1">
								<button type="button" class={button} disabled={busy !== null || row.status === 'sending'} onclick={() => act(row, 'retry')}>{t('notify.log.retry')}</button>
								<button type="button" class={button} disabled={busy !== null || row.status === 'sending'} onclick={() => act(row, 'delete')}>{t('notify.remove')}</button>
							</div>
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
	{#if next}<button type="button" class="{button} mt-3" onclick={() => load(true)}>{t('notify.log.more')}</button>{/if}
{/if}
