<!--
  Faza 46 — "Brakujące pliki" in Ostrzeżenia: items whose file is gone
  (checked twice, never during a "folder unavailable"), where Lisek expected
  it, since when and why, and what to do: check again, remove from Lisek
  (the file is gone anyway), remove and wait for a re-upload, link to a
  moved file, snooze 7 days. A banner says when a whole folder is
  unavailable (a disk unmounted?): then nothing is marked missing.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { safeCall } from '$lib/util/dispose';
	import {
		cancelCheck,
		fetchMissing,
		filesErrorKey,
		missingAction,
		relink,
		startCheck,
		type MissingResponse,
		type MissingRow,
		episodeCode
	} from './api';

	let { token, onchange }: { token: string; onchange?: () => void } = $props();

	let data = $state<MissingResponse | null>(null);
	let loading = $state(true);
	let errorKey = $state('');
	let message = $state('');
	let selected = $state<string[]>([]);
	let library = $state('');
	let reason = $state('');
	let query = $state('');
	let busy = $state(false);
	let confirm = $state<null | { action: 'remove' | 'remove_reupload'; ids: string[] }>(null);
	let copied = $state('');

	async function load() {
		try {
			data = await fetchMissing(token);
			errorKey = '';
		} catch (e) {
			errorKey = filesErrorKey(e);
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		void load();
		// While a check runs, follow it.
		const timer = setInterval(() => {
			if (data?.check.running) void load();
		}, 2000);
		return () => safeCall('missing files timer', () => clearInterval(timer));
	});

	const libraries = $derived([
		...new Map((data?.items ?? []).map((i) => [i.library_id, i.library_name])).entries()
	]);
	const rows = $derived(
		(data?.items ?? []).filter(
			(i) =>
				(!library || i.library_id === library) &&
				(!reason || i.missing_reason === reason) &&
				(!query || `${i.title} ${i.file_path}`.toLowerCase().includes(query.toLowerCase()))
		)
	);
	const candidates = $derived(new Map((data?.relink ?? []).map((c) => [c.missing_id, c])));

	function label(i: MissingRow): string {
		return i.season_number != null
			? `${i.title} · ${episodeCode(i.season_number, i.episode_number)}`
			: i.year
				? `${i.title} (${i.year})`
				: i.title;
	}

	async function act(action: string, ids: string[]) {
		if (ids.length === 0) return;
		busy = true;
		message = '';
		try {
			const r = await missingAction(token, action, ids);
			message = t(`files.missing.done.${action}`, { count: r.changed });
			selected = selected.filter((id) => !ids.includes(id));
			await load();
			onchange?.();
		} catch (e) {
			message = t(filesErrorKey(e));
		} finally {
			busy = false;
			confirm = null;
		}
	}

	async function doRelink(missingId: string, candidateId: string) {
		busy = true;
		try {
			await relink(token, missingId, candidateId);
			message = t('files.missing.relinked');
			await load();
			onchange?.();
		} catch (e) {
			message = t(filesErrorKey(e));
		} finally {
			busy = false;
		}
	}

	async function checkAll() {
		try {
			await startCheck(token, 'all');
			await load();
		} catch (e) {
			message = t(filesErrorKey(e));
		}
	}

	async function copy(path: string) {
		try {
			await navigator.clipboard.writeText(path);
			copied = path;
			setTimeout(() => (copied = ''), 1500);
		} catch {
			copied = '';
		}
	}

	const button =
		'inline-flex items-center gap-1 rounded-md border border-white/15 px-2 py-1 text-xs text-neutral-200 hover:border-gold hover:text-gold disabled:opacity-50';
</script>

<section
	class="rounded-xl border border-white/10 bg-surface/60 p-4"
	data-testid="missing-files"
	aria-busy={loading}
>
	<div class="flex flex-wrap items-center justify-between gap-3">
		<h2 class="flex items-center gap-2 text-lg font-semibold text-neutral-100">
			<Icon name="file_x" class="size-5 text-gold" />{t('files.missing.title')}
			{#if data?.items.length}<span class="rounded-full bg-amber-500/20 px-2 text-xs text-amber-200"
					>{data.items.length}</span
				>{/if}
		</h2>
		<div class="flex flex-wrap items-center gap-2">
			{#if data?.check.running}
				<span class="text-xs text-neutral-300" data-testid="check-progress">
					{t('files.missing.checking', { done: data.check.done, total: data.check.total })}
				</span>
				<button type="button" class={button} onclick={() => cancelCheck(token).then(load)}
					>{t('files.cancel')}</button
				>
			{:else}
				<button type="button" class={button} onclick={checkAll} data-testid="check-all"
					><Icon name="file_search" class="size-3.5" />{t('files.missing.check_all')}</button
				>
			{/if}
		</div>
	</div>
	<p class="mt-1 text-xs text-neutral-400">{t('files.missing.hint')}</p>

	{#each data?.alerts ?? [] as a (a.root)}
		<div
			class="mt-3 flex items-start gap-2 rounded-lg border border-red-400/40 bg-red-500/10 p-3 text-sm text-red-100"
			role="alert"
			data-testid="storage-alert"
		>
			<Icon name="hard_drive" class="mt-0.5 size-4 shrink-0" />
			<span>
				<span class="font-semibold"
					>{t(`files.alert.${a.kind}`, { path: a.root, library: a.library_name })}</span
				>
				<span class="block text-xs text-red-200/80"
					>{a.kind === 'mass_missing'
						? t('files.alert.mass_detail', { absent: a.absent, total: a.total })
						: t('files.alert.folder_detail')}</span
				>
			</span>
		</div>
	{/each}

	{#if data?.uploading.length}
		<div class="mt-3 rounded-lg bg-white/5 p-3 text-xs text-neutral-300" data-testid="uploading">
			<p class="flex items-center gap-2 font-semibold text-neutral-200">
				<Icon name="upload" class="size-3.5" />{t('files.missing.uploading', {
					count: data.uploading.length
				})}
			</p>
			<ul class="mt-1 space-y-0.5">
				{#each data.uploading.slice(0, 20) as u (u.path)}<li class="font-mono break-all">
						{u.path}
					</li>{/each}
			</ul>
		</div>
	{/if}

	{#if loading}
		<p class="mt-4 text-sm text-neutral-400">{t('common.loading')}</p>
	{:else if errorKey}
		<p class="mt-4 text-sm text-red-300" role="alert">
			{t(errorKey)}
			<button type="button" class="underline" onclick={load}>{t('common.retry')}</button>
		</p>
	{:else if !data?.items.length}
		<p class="mt-4 flex items-center gap-2 text-sm text-neutral-400">
			<Icon name="check" class="size-4 text-emerald-300" />{t('files.missing.none')}
		</p>
	{:else}
		<div class="mt-4 flex flex-wrap items-center gap-2">
			<input
				type="search"
				bind:value={query}
				placeholder={t('files.missing.search')}
				aria-label={t('files.missing.search')}
				class="min-w-0 flex-1 rounded-md border border-white/15 bg-black/30 px-2 py-1 text-sm"
			/>
			<select
				bind:value={library}
				aria-label={t('files.missing.library')}
				class="rounded-md border border-white/15 bg-black/30 py-1 pr-8 pl-2 text-sm"
			>
				<option value="">{t('files.missing.all_libraries')}</option>
				{#each libraries as [id, name] (id)}<option value={id}>{name}</option>{/each}
			</select>
			<select
				bind:value={reason}
				aria-label={t('files.missing.reason')}
				class="rounded-md border border-white/15 bg-black/30 py-1 pr-8 pl-2 text-sm"
			>
				<option value="">{t('files.missing.all_reasons')}</option>
				<option value="not_found">{t('files.reason.not_found')}</option>
				<option value="no_access">{t('files.reason.no_access')}</option>
			</select>
		</div>
		{#if selected.length}
			<div
				class="mt-3 flex flex-wrap items-center gap-2 rounded-lg bg-white/5 p-2 text-xs"
				data-testid="bulk"
			>
				<span class="text-neutral-300"
					>{t('files.missing.selected', { count: selected.length })}</span
				>
				<button
					type="button"
					class={button}
					disabled={busy}
					onclick={() => act('recheck', selected)}>{t('files.missing.recheck')}</button
				>
				<button type="button" class={button} disabled={busy} onclick={() => act('snooze', selected)}
					>{t('files.missing.snooze')}</button
				>
				<button
					type="button"
					class={button}
					disabled={busy}
					onclick={() => (confirm = { action: 'remove_reupload', ids: [...selected] })}
					>{t('files.missing.remove_reupload')}</button
				>
				<button
					type="button"
					class="{button} text-red-300"
					disabled={busy}
					onclick={() => (confirm = { action: 'remove', ids: [...selected] })}
					>{t('files.missing.remove')}</button
				>
			</div>
		{/if}
		<ul class="mt-3 divide-y divide-white/5" data-testid="missing-list">
			{#each rows as i (i.id)}
				{@const candidate = candidates.get(i.id)}
				<li class="flex flex-col gap-2 py-3 md:flex-row md:items-start" data-missing={i.id}>
					<input
						type="checkbox"
						class="mt-1 self-start"
						checked={selected.includes(i.id)}
						onchange={(e) =>
							(selected = (e.currentTarget as HTMLInputElement).checked
								? [...selected, i.id]
								: selected.filter((s) => s !== i.id))}
						aria-label={label(i)}
					/>
					<div class="min-w-0 flex-1">
						<p class="text-sm font-medium text-neutral-100">
							{label(i)}
							<span class="text-xs font-normal text-neutral-400">· {i.library_name}</span>
						</p>
						<p class="mt-0.5 flex items-start gap-1 text-xs">
							<span class="min-w-0 font-mono break-all text-neutral-300">{i.file_path}</span>
							<button
								type="button"
								class="shrink-0 text-neutral-400 hover:text-gold"
								onclick={() => copy(i.file_path)}
								aria-label={t('dashboard.copy')}
								title={t('dashboard.copy')}
							>
								<Icon name={copied === i.file_path ? 'check' : 'copy'} class="size-3.5" />
							</button>
						</p>
						<p class="mt-0.5 flex flex-wrap gap-x-1.5 text-xs text-neutral-400">
							<span>{t(`files.reason.${i.missing_reason ?? 'not_found'}`)}</span>
							{#if i.missing_since}
								<span aria-hidden="true">·</span>
								<span
									>{t('files.missing.since', {
										time: new Date(i.missing_since).toLocaleString()
									})}</span
								>
							{/if}
							{#if i.missing_snoozed_until && new Date(i.missing_snoozed_until) > new Date()}
								<span aria-hidden="true">·</span>
								<span
									>{t('files.missing.snoozed_until', {
										time: new Date(i.missing_snoozed_until).toLocaleDateString()
									})}</span
								>
							{/if}
						</p>
						{#if candidate}
							<p
								class="mt-1 flex flex-wrap items-center gap-2 text-xs text-sky-200"
								data-testid="relink-hint"
							>
								<span class="flex min-w-0 items-start gap-1.5">
									<Icon name="link" class="mt-px size-3.5 shrink-0" />
									<span class="min-w-0 break-all"
										>{t('files.missing.moved', { path: candidate.candidate_path })}</span
									>
								</span>
								<button
									type="button"
									class={button}
									disabled={busy}
									onclick={() => doRelink(i.id, candidate.candidate_id)}
									>{t('files.missing.relink')}</button
								>
							</p>
						{/if}
					</div>
					<div class="flex flex-wrap gap-1.5 md:justify-end">
						<button
							type="button"
							class={button}
							disabled={busy}
							onclick={() => act('recheck', [i.id])}>{t('files.missing.recheck')}</button
						>
						<button
							type="button"
							class={button}
							disabled={busy}
							onclick={() => act('snooze', [i.id])}>{t('files.missing.snooze')}</button
						>
						<button
							type="button"
							class={button}
							disabled={busy}
							onclick={() => (confirm = { action: 'remove_reupload', ids: [i.id] })}
							>{t('files.missing.remove_reupload')}</button
						>
						<button
							type="button"
							class="{button} text-red-300"
							disabled={busy}
							onclick={() => (confirm = { action: 'remove', ids: [i.id] })}
							data-testid="missing-remove">{t('files.missing.remove')}</button
						>
					</div>
				</li>
			{/each}
		</ul>
	{/if}
	{#if message}<p class="mt-3 text-sm text-gold" role="status">{message}</p>{/if}
</section>

{#if confirm}
	{@const c = confirm}
	<Modal
		title={c.action === 'remove' ? t('files.missing.remove') : t('files.missing.remove_reupload')}
		size="sm"
		{busy}
		onclose={() => (confirm = null)}
	>
		<p class="text-sm text-neutral-200">
			{c.action === 'remove'
				? t('files.missing.confirm_remove', { count: c.ids.length })
				: t('files.missing.confirm_remove_reupload', { count: c.ids.length })}
		</p>
		{#snippet footer()}
			<button
				type="button"
				class="rounded-lg px-4 py-2 text-sm text-neutral-300 hover:text-white"
				onclick={() => (confirm = null)}>{t('files.cancel')}</button
			>
			<button
				type="button"
				class="rounded-lg bg-red-600 px-4 py-2 text-sm font-semibold text-white hover:bg-red-500 disabled:opacity-50"
				disabled={busy}
				onclick={() => act(c.action, c.ids)}
				data-testid="missing-confirm"
			>
				{t('files.remove.confirm')}
			</button>
		{/snippet}
	</Modal>
{/if}
