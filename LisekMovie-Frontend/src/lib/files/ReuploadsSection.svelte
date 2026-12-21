<!--
  Faza 46 — "Oczekujące re-uploady": what Lisek waits for, how long still,
  how far a series got ("12/24"), whether the old file is still on the disk
  unchanged ("czekam na nowy"). Actions: scan the library now, extend by 7
  days, cancel (the users' kept data goes with it: asked first), history.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { startScan } from '$lib/admin/libraries';
	import {
		cancelReupload,
		extendReupload,
		fetchReuploads,
		filesErrorKey,
		timeLeft,
		type ReuploadGroup,
		episodeCode
	} from './api';

	let { token, onchange }: { token: string; onchange?: () => void } = $props();

	let groups = $state<ReuploadGroup[]>([]);
	let loading = $state(true);
	let errorKey = $state('');
	let message = $state('');
	let open = $state<string | null>(null);
	let cancelling = $state<ReuploadGroup | null>(null);
	let busy = $state(false);

	async function load() {
		try {
			groups = await fetchReuploads(token);
			errorKey = '';
		} catch (e) {
			errorKey = filesErrorKey(e);
		} finally {
			loading = false;
		}
	}
	onMount(() => void load());

	async function run(what: () => Promise<unknown>, done: string) {
		busy = true;
		message = '';
		try {
			await what();
			message = t(done);
			await load();
			onchange?.();
		} catch (e) {
			message = t(filesErrorKey(e));
		} finally {
			busy = false;
			cancelling = null;
		}
	}

	function left(iso: string) {
		const l = timeLeft(iso);
		return t('files.reupload.left', { days: l.days, hours: l.hours });
	}

	const button =
		'inline-flex items-center gap-1 rounded-md border border-white/15 px-2 py-1 text-xs text-neutral-200 hover:border-gold hover:text-gold disabled:opacity-50';
</script>

<section
	class="rounded-xl border border-white/10 bg-surface/60 p-4"
	data-testid="reuploads"
	aria-busy={loading}
>
	<h2 class="flex items-center gap-2 text-lg font-semibold text-neutral-100">
		<Icon name="upload" class="size-5 text-gold" />{t('files.reupload.title')}
		{#if groups.filter((g) => g.status === 'waiting').length}
			<span class="rounded-full bg-gold/20 px-2 text-xs text-gold"
				>{groups.filter((g) => g.status === 'waiting').length}</span
			>
		{/if}
	</h2>
	<p class="mt-1 text-xs text-neutral-400">{t('files.reupload.hint')}</p>
	{#if loading}
		<p class="mt-4 text-sm text-neutral-400">{t('common.loading')}</p>
	{:else if errorKey}
		<p class="mt-4 text-sm text-red-300" role="alert">
			{t(errorKey)}
			<button type="button" class="underline" onclick={load}>{t('common.retry')}</button>
		</p>
	{:else if groups.length === 0}
		<p class="mt-4 text-sm text-neutral-400">{t('files.reupload.none')}</p>
	{:else}
		<ul class="mt-3 divide-y divide-white/5">
			{#each groups as g (g.group_id)}
				<li class="py-3" data-group={g.group_id} data-status={g.status}>
					<div class="flex flex-col gap-2 md:flex-row md:items-start md:justify-between">
						<div class="min-w-0">
							<p class="text-sm font-medium text-neutral-100">
								{g.title}
								<span class="text-xs font-normal text-neutral-400"
									>· {t(`files.reupload.scope.${g.scope}`)} · {t(
										`files.reupload.mode.${g.mode}`
									)}</span
								>
							</p>
							<p class="mt-0.5 flex flex-wrap items-center gap-x-3 text-xs text-neutral-400">
								{#if g.status === 'waiting'}
									<span class="flex items-center gap-1 text-gold"
										><Icon name="clock" class="size-3.5" />{left(g.expires_at)}</span
									>
								{:else}
									<span class="flex items-center gap-1 text-emerald-300"
										><Icon name="check" class="size-3.5" />{t('files.reupload.done')}</span
									>
								{/if}
								{#if g.total > 1}<span data-testid="reupload-progress"
										>{t('files.reupload.progress', { done: g.fulfilled, total: g.total })}</span
									>{/if}
								<span
									>{t('files.reupload.by', {
										name: g.created_by_name,
										time: new Date(g.created_at).toLocaleString()
									})}</span
								>
							</p>
							{#if g.old_file_present > 0 && g.status === 'waiting'}
								<p class="mt-1 text-xs text-amber-200" data-testid="old-file-present">
									{t('files.reupload.old_file_present')}
								</p>
							{/if}
						</div>
						<div class="flex flex-wrap gap-1.5">
							{#if g.status === 'waiting'}
								<button
									type="button"
									class={button}
									disabled={busy}
									onclick={() =>
										run(() => startScan(token, g.library_id), 'files.reupload.scan_started')}
									>{t('files.reupload.scan_now')}</button
								>
								<button
									type="button"
									class={button}
									disabled={busy}
									onclick={() =>
										run(() => extendReupload(token, g.group_id, 7), 'files.reupload.extended')}
									>{t('files.reupload.extend')}</button
								>
								<button
									type="button"
									class="{button} text-red-300"
									disabled={busy}
									onclick={() => (cancelling = g)}>{t('files.reupload.cancel')}</button
								>
							{/if}
							<button
								type="button"
								class={button}
								aria-expanded={open === g.group_id}
								onclick={() => (open = open === g.group_id ? null : g.group_id)}
								>{t('files.reupload.history')}</button
							>
						</div>
					</div>
					{#if open === g.group_id}
						<ul class="mt-2 space-y-0.5 rounded-lg bg-black/20 p-2 text-xs text-neutral-300">
							{#each g.rows as r (r.id)}
								<li class="flex flex-wrap gap-x-2">
									{#if r.season_number != null}<span
											>{episodeCode(r.season_number, r.episode_number)}</span
										>{/if}
									<span class="font-mono break-all text-neutral-400">{r.old_path}</span>
									<span class={r.status === 'fulfilled' ? 'text-emerald-300' : 'text-neutral-400'}
										>{t(`files.reupload.status.${r.status}`)}</span
									>
								</li>
							{/each}
						</ul>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
	{#if message}<p class="mt-3 text-sm text-gold" role="status">{message}</p>{/if}
</section>

{#if cancelling}
	{@const g = cancelling}
	<Modal title={t('files.reupload.cancel')} size="sm" {busy} onclose={() => (cancelling = null)}>
		<p class="text-sm text-neutral-200">{t('files.reupload.cancel_warning', { title: g.title })}</p>
		{#snippet footer()}
			<button
				type="button"
				class="rounded-lg px-4 py-2 text-sm text-neutral-300 hover:text-white"
				onclick={() => (cancelling = null)}>{t('files.cancel')}</button
			>
			<button
				type="button"
				class="rounded-lg bg-red-600 px-4 py-2 text-sm font-semibold text-white hover:bg-red-500"
				disabled={busy}
				onclick={() => run(() => cancelReupload(token, g.group_id), 'files.reupload.cancelled')}
				>{t('files.reupload.cancel')}</button
			>
		{/snippet}
	</Modal>
{/if}
