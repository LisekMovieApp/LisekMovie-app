<!--
  Faza 42 — Admin → Zgłoszenia: problem reports sent from the apps
  ("Zgłoś problem"). A list (newest first, filtered by status) and the
  chosen report: the whole description, the app and device, the picture
  and the app's log as plain text, a "Copy" button, a note, and
  "Mark as resolved" / "Delete". Description and log are text, never HTML.
-->
<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { t, getLocale } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import { appLabel } from '$lib/devices/labels';
	import {
		PAGE_SIZE,
		deleteReport,
		fetchReport,
		fetchReportScreenshot,
		fetchReports,
		firstLine,
		reportAsText,
		updateReport,
		type Report,
		type ReportFilter,
		type ReportStatus,
		type ReportSummary
	} from '$lib/admin/reports';

	const FILTERS: ReportFilter[] = ['new', 'seen', 'resolved', 'all'];
	const STATUS_STYLE: Record<ReportStatus, string> = {
		new: 'bg-gold/20 text-gold',
		seen: 'bg-sky-500/15 text-sky-300',
		resolved: 'bg-emerald-500/15 text-emerald-300'
	};

	const token = () => getSessionCookieClientSide() ?? '';
	let filter = $state<ReportFilter>('new');
	let items = $state<ReportSummary[]>([]);
	let more = $state(false);
	let loading = $state(false);
	let failed = $state(false);
	let report = $state<Report | null>(null);
	let picture = $state<string | null>(null);
	let note = $state('');
	let busy = $state(false);
	let confirmDelete = $state(false);

	const selectedId = $derived(page.url.searchParams.get('id'));

	function when(iso: string): string {
		return new Intl.DateTimeFormat(getLocale(), { dateStyle: 'medium', timeStyle: 'short' }).format(
			new Date(iso)
		);
	}

	function app(item: Pick<ReportSummary, 'app' | 'app_version'>): string {
		const name = item.app && item.app !== 'unknown' ? appLabel(item.app) : '';
		return [name, item.app_version].filter(Boolean).join(' ');
	}

	async function load(append = false) {
		loading = true;
		try {
			const before = append ? items.at(-1)?.created_at : undefined;
			const next = await fetchReports(token(), filter, before);
			items = append ? [...items, ...next] : next;
			more = next.length === PAGE_SIZE;
			failed = false;
		} catch {
			failed = true;
		} finally {
			loading = false;
		}
	}

	function open(id: string | null) {
		const url = new URL(page.url);
		if (id) url.searchParams.set('id', id);
		else url.searchParams.delete('id');
		void goto(resolve(`/admin/reports${url.search}` as '/admin/reports'), {
			keepFocus: true,
			noScroll: !id
		});
	}

	async function show(id: string) {
		if (picture) URL.revokeObjectURL(picture);
		picture = null;
		confirmDelete = false;
		try {
			report = await fetchReport(token(), id);
			note = report.admin_note ?? '';
			if (report.status === 'new') {
				await updateReport(token(), id, { status: 'seen' });
				report.status = 'seen';
				items = items.map((i) => (i.id === id ? { ...i, status: 'seen' } : i));
			}
			if (report.has_screenshot)
				picture = await fetchReportScreenshot(token(), id).catch(() => null);
		} catch {
			report = null;
			showToast('error', t('reports_admin.load_failed'));
		}
	}

	async function setStatus(status: ReportStatus) {
		if (!report) return;
		busy = true;
		try {
			await updateReport(token(), report.id, { status, admin_note: note });
			report.status = status;
			report.admin_note = note.trim() || null;
			items = items.map((i) => (i.id === report!.id ? { ...i, status } : i));
			showToast('success', t('reports_admin.saved'));
		} catch {
			showToast('error', t('reports_admin.action_failed'));
		} finally {
			busy = false;
		}
	}

	async function remove() {
		if (!report) return;
		if (!confirmDelete) {
			confirmDelete = true;
			return;
		}
		busy = true;
		try {
			const id = report.id;
			await deleteReport(token(), id);
			items = items.filter((i) => i.id !== id);
			showToast('success', t('reports_admin.deleted'));
			open(null);
		} catch {
			showToast('error', t('reports_admin.action_failed'));
		} finally {
			busy = false;
			confirmDelete = false;
		}
	}

	async function copy(text: string) {
		try {
			await navigator.clipboard.writeText(text);
			showToast('success', t('reports_admin.copied'));
		} catch {
			showToast('error', t('reports_admin.action_failed'));
		}
	}

	$effect(() => {
		void filter;
		untrack(() => void load());
	});

	$effect(() => {
		const id = selectedId;
		// Only the address drives this; what `show` reads must not re-run it.
		untrack(() => {
			if (id) void show(id);
			else report = null;
		});
	});

	onMount(() => () => {
		if (picture) URL.revokeObjectURL(picture);
	});

	const chip = (active: boolean) =>
		`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
			active
				? 'border-gold bg-gold/15 text-gold'
				: 'border-neutral-700 text-neutral-400 hover:border-neutral-500 hover:text-neutral-200'
		}`;
</script>

<main class="min-h-screen bg-base px-4 py-12 md:px-8">
	<div class="mx-auto max-w-5xl">
		<h1 class="flex items-center gap-2 text-2xl font-semibold text-neutral-100">
			<Icon name="flag" class="size-6 shrink-0 text-gold" />{t('reports_admin.title')}
		</h1>
		<p class="mt-1 text-sm text-neutral-400">{t('reports_admin.hint')}</p>

		{#if selectedId}
			<button
				type="button"
				onclick={() => open(null)}
				class="mt-6 flex items-center gap-1 text-sm text-neutral-300 hover:text-gold"
			>
				<Icon name="back" class="size-4" />{t('reports_admin.back')}
			</button>
			{#if !report}
				<div class="mt-4 h-60 animate-pulse rounded-xl bg-white/5" aria-busy="true"></div>
			{:else}
				<article class="card mt-4" data-testid="report-detail">
					<div class="flex flex-wrap items-center gap-2 text-sm text-neutral-300">
						<span class="rounded px-2 py-0.5 text-xs font-medium {STATUS_STYLE[report.status]}">
							{t(`reports_admin.status.${report.status}`)}
						</span>
						<span>{when(report.created_at)}</span>
						<span class="text-neutral-500">·</span>
						<span>{report.username ?? t('reports_admin.deleted_user')}</span>
						<span class="text-neutral-500">·</span>
						<span>{t(`reports_admin.category.${report.category}`)}</span>
					</div>

					<p class="mt-4 whitespace-pre-wrap text-base text-neutral-100">{report.description}</p>

					<dl class="mt-5 grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2">
						<div>
							<dt>{t('reports_admin.app')}</dt>
							<dd>{app(report) || '-'}</dd>
						</div>
						<div>
							<dt>{t('reports_admin.system')}</dt>
							<dd>{[report.platform, report.os_version].filter(Boolean).join(', ') || '-'}</dd>
						</div>
						<div>
							<dt>{t('reports_admin.device')}</dt>
							<dd>{report.device ?? '-'}</dd>
						</div>
						<div>
							<dt>{t('reports_admin.language')}</dt>
							<dd>{report.language ?? '-'}</dd>
						</div>
						<div>
							<dt>{t('reports_admin.screen')}</dt>
							<dd>{report.screen ?? '-'}</dd>
						</div>
						<div>
							<dt>{t('reports_admin.media')}</dt>
							<dd>
								{#if report.media_id && report.media_title}
									<a
										class="text-gold hover:underline"
										href={resolve(`/media/${report.media_id}` as '/')}>{report.media_title}</a
									>
								{:else}
									{report.media_id ?? '-'}
								{/if}
							</dd>
						</div>
						<div>
							<dt>{t('reports_admin.server_version')}</dt>
							<dd>{report.server_version}</dd>
						</div>
					</dl>

					{#if picture}
						<button
							type="button"
							class="mt-5 block"
							onclick={() => picture && window.open(picture, '_blank', 'noopener')}
						>
							<img
								src={picture}
								alt={t('reports_admin.screenshot')}
								class="max-h-[480px] rounded-lg border border-white/10"
							/>
						</button>
					{/if}

					<div class="mt-6">
						<div class="flex items-center justify-between gap-2">
							<h2 class="text-sm font-medium text-neutral-200">{t('reports_admin.log')}</h2>
							{#if report.log}
								<button type="button" class="small" onclick={() => copy(report!.log ?? '')}
									>{t('reports_admin.copy_log')}</button
								>
							{/if}
						</div>
						{#if report.log}
							<pre class="log mt-2">{report.log}</pre>
						{:else}
							<p class="mt-2 text-sm text-neutral-500">{t('reports_admin.no_log')}</p>
						{/if}
					</div>

					<label class="mt-6 block text-sm text-neutral-300">
						{t('reports_admin.note')}
						<textarea
							bind:value={note}
							maxlength="2000"
							rows="2"
							placeholder={t('reports_admin.note_placeholder')}></textarea>
					</label>

					<div class="mt-5 flex flex-wrap gap-2">
						{#if report.status !== 'resolved'}
							<button
								type="button"
								class="primary"
								disabled={busy}
								onclick={() => setStatus('resolved')}
							>
								<Icon name="check" class="size-4" />{t('reports_admin.resolve')}
							</button>
						{:else}
							<button type="button" class="small" disabled={busy} onclick={() => setStatus('seen')}
								>{t('reports_admin.reopen')}</button
							>
						{/if}
						{#if note.trim() !== (report.admin_note ?? '')}
							<button
								type="button"
								class="small"
								disabled={busy}
								onclick={() => setStatus(report!.status)}>{t('reports_admin.save_note')}</button
							>
						{/if}
						<button type="button" class="small" onclick={() => copy(reportAsText(report!))}
							>{t('reports_admin.copy_all')}</button
						>
						<button type="button" class="small danger" disabled={busy} onclick={remove}>
							<Icon name="trash" class="size-4" />{confirmDelete
								? t('reports_admin.confirm_delete')
								: t('reports_admin.delete')}
						</button>
					</div>
				</article>
			{/if}
		{:else}
			<div
				class="mt-6 flex flex-wrap items-center gap-2"
				role="group"
				aria-label={t('reports_admin.filter')}
			>
				{#each FILTERS as value (value)}
					<button
						type="button"
						aria-pressed={filter === value}
						onclick={() => (filter = value)}
						class={chip(filter === value)}
					>
						{t(`reports_admin.filter_${value}`)}
					</button>
				{/each}
				<button
					type="button"
					class="ml-auto {chip(false)}"
					disabled={loading}
					onclick={() => load()}
				>
					{t('reports_admin.refresh')}
				</button>
			</div>

			{#if failed}
				<p class="mt-6 text-red-300" role="alert">
					{t('reports_admin.load_failed')}
					<button type="button" class="ml-2 underline" onclick={() => load()}
						>{t('common.retry')}</button
					>
				</p>
			{:else if loading && items.length === 0}
				<div class="mt-6 h-40 animate-pulse rounded-xl bg-white/5" aria-busy="true"></div>
			{:else if items.length === 0}
				<p class="mt-10 text-center text-sm text-neutral-500">{t('reports_admin.empty')}</p>
			{:else}
				<div class="mt-4 overflow-x-auto rounded-xl border border-white/10">
					<table class="w-full text-left text-sm">
						<thead class="bg-white/5 text-xs text-neutral-400">
							<tr>
								<th>{t('reports_admin.col_date')}</th>
								<th>{t('reports_admin.col_user')}</th>
								<th>{t('reports_admin.col_app')}</th>
								<th>{t('reports_admin.col_category')}</th>
								<th>{t('reports_admin.col_description')}</th>
								<th><span class="sr-only">{t('reports_admin.screenshot')}</span></th>
							</tr>
						</thead>
						<tbody>
							{#each items as item (item.id)}
								<tr
									class="cursor-pointer border-t border-white/5 hover:bg-white/5 {item.status ===
									'new'
										? 'font-medium text-neutral-100'
										: 'text-neutral-300'}"
									onclick={() => open(item.id)}
								>
									<td class="whitespace-nowrap">
										<span
											class="mr-1 inline-block size-2 rounded-full {item.status === 'new'
												? 'bg-gold'
												: item.status === 'resolved'
													? 'bg-emerald-400'
													: 'bg-transparent'}"
										></span>
										{when(item.created_at)}
									</td>
									<td>{item.username ?? t('reports_admin.deleted_user')}</td>
									<td class="whitespace-nowrap">{app(item) || '-'}</td>
									<td>{t(`reports_admin.category.${item.category}`)}</td>
									<td class="max-w-md truncate">
										<a
											href={resolve(`/admin/reports?id=${item.id}` as '/admin/reports')}
											onclick={(e) => {
												e.preventDefault();
												open(item.id);
											}}
										>
											{firstLine(item.description)}
										</a>
									</td>
									<td
										>{#if item.has_screenshot}<Icon
												name="camera"
												class="size-4 text-neutral-400"
											/>{/if}</td
									>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
				{#if more}
					<div class="mt-4 text-center">
						<button type="button" class="small" disabled={loading} onclick={() => load(true)}
							>{t('reports_admin.more')}</button
						>
					</div>
				{/if}
			{/if}
		{/if}
	</div>
</main>

<style>
	.card {
		border: 1px solid rgb(255 255 255 / 0.1);
		border-radius: 1rem;
		background: rgb(255 255 255 / 0.03);
		padding: 1.25rem;
	}
	th,
	td {
		padding: 0.6rem 0.75rem;
	}
	dt {
		font-size: 0.75rem;
		color: rgb(163 163 163);
	}
	dd {
		color: rgb(229 229 229);
		overflow-wrap: anywhere;
	}
	.log {
		max-height: 420px;
		overflow: auto;
		border: 1px solid #262626;
		border-radius: 0.5rem;
		background: #0a0a0a;
		padding: 0.75rem;
		font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
		font-size: 0.75rem;
		line-height: 1.4;
		color: rgb(212 212 212);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	textarea {
		display: block;
		width: 100%;
		margin-top: 0.35rem;
		border: 1px solid #404040;
		border-radius: 0.5rem;
		padding: 0.55rem 0.7rem;
		background: #111;
		color: white;
	}
	button.primary,
	button.small {
		display: inline-flex;
		align-items: center;
		gap: 0.35rem;
		border-radius: 0.5rem;
		padding: 0.45rem 0.9rem;
		font-size: 0.875rem;
	}
	button.primary {
		border: 1px solid var(--color-gold);
		background: var(--color-gold);
		font-weight: 500;
		color: #111;
	}
	button.small {
		border: 1px solid #404040;
		color: rgb(229 229 229);
	}
	button.small:hover {
		border-color: var(--color-gold-dim, #a08030);
	}
	button.danger {
		color: rgb(252 165 165);
	}
	button:disabled {
		opacity: 0.5;
	}
	button:focus-visible,
	a:focus-visible,
	textarea:focus-visible {
		outline: 2px solid var(--color-gold);
		outline-offset: 2px;
	}
</style>
