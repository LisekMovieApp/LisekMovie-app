<!--
  Faza 46 — removing a film, concert, episode, season or series, or starting
  a re-upload. Nothing happens on disk until the last button:

  1. The mode: only from Lisek (files stay; "do not add again" optional),
     from Lisek and the disk, or a re-upload (a: I replace the file myself,
     b: remove the file too). Disk modes are greyed out with the reason when
     the folder cannot be written to (a read-only Docker volume...).
  2. The plan from the server: rows, files with sizes (companions can be
     unticked), folders that will be empty, who is affected (watching now,
     TV, collections, my list, users' data), problems found beforehand.
  3. The confirmation in proportion: one button for a film only from Lisek;
     typing USUŃ (or the title) for anything on disk and for seasons/series.
  4. The result: everything done, or exactly which files could not go and
     why (those items stay in Lisek), with "Spróbuj ponownie".
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Modal from '$lib/components/Modal.svelte';
	import Icon from '$lib/components/Icon.svelte';
	import {
		fetchPlan,
		filesErrorKey,
		formatBytes,
		removeItems,
		type Plan,
		type PlanRequest,
		type RemoveMode,
		type RemoveOutcome,
		type RemoveScope,
		episodeCode
	} from './api';
	import { AdminApiError } from '$lib/admin/api';

	let {
		token,
		itemId,
		scope,
		season = null,
		reupload = false,
		onclose,
		ondone
	}: {
		token: string;
		itemId: string;
		scope: RemoveScope;
		season?: number | null;
		/** Opened from "Re-upload…": the re-upload mode is chosen. */
		reupload?: boolean;
		onclose: () => void;
		ondone: (outcome: RemoveOutcome, plan: Plan) => void;
	} = $props();

	type Choice = 'library' | 'disk' | 'reupload';
	// svelte-ignore state_referenced_locally
	let choice = $state<Choice>(reupload ? 'reupload' : 'library');
	let reuploadKind = $state<'keep' | 'delete'>('keep');
	let excludeFromScan = $state(false);
	let keepCompanions = $state<string[]>([]);
	let endSessions = $state(false);
	let typed = $state('');
	let plan = $state<Plan | null>(null);
	/** What the disk allows (a plan in disk mode, asked once). */
	let diskPlan = $state<Plan | null>(null);
	let loading = $state(true);
	let busy = $state(false);
	let errorKey = $state('');
	let outcome = $state<RemoveOutcome | null>(null);

	const mode = $derived<RemoveMode>(
		choice === 'library'
			? 'library'
			: choice === 'disk'
				? 'disk'
				: reuploadKind === 'keep'
					? 'reupload_keep'
					: 'reupload_delete'
	);
	const touchesDisk = $derived(mode === 'disk' || mode === 'reupload_delete');
	const diskBlocked = $derived(diskPlan !== null && !diskPlan.disk_writable);

	function request(): PlanRequest {
		return {
			item_id: itemId,
			scope,
			season,
			mode,
			exclude_from_scan: choice === 'library' && excludeFromScan,
			keep_companions: keepCompanions,
			skip_items: []
		};
	}

	let generation = 0;
	async function load() {
		const mine = ++generation;
		loading = true;
		errorKey = '';
		try {
			const next = await fetchPlan(token, request());
			if (mine === generation) plan = next;
		} catch (e) {
			if (mine === generation) errorKey = filesErrorKey(e);
		} finally {
			if (mine === generation) loading = false;
		}
	}

	$effect(() => {
		// Ask again whenever the choices change.
		void mode;
		void excludeFromScan;
		void keepCompanions.length;
		typed = '';
		void load();
	});

	$effect(() => {
		// Once: what the disk allows (greys out the disk modes up front).
		void fetchPlan(token, {
			item_id: itemId,
			scope,
			season,
			mode: 'disk',
			exclude_from_scan: false,
			keep_companions: [],
			skip_items: []
		})
			.then((p) => (diskPlan = p))
			.catch(() => {});
	});

	function toggleCompanion(path: string, keep: boolean) {
		keepCompanions = keep ? [...keepCompanions, path] : keepCompanions.filter((p) => p !== path);
	}

	const canConfirm = $derived(
		!!plan &&
			!loading &&
			!busy &&
			plan.items.length > 0 &&
			!(touchesDisk && !plan.disk_writable) &&
			!(plan.waiting_group && choice === 'reupload') &&
			(!plan.typed_confirmation || isConfirmed(typed, plan.title))
	);

	function isConfirmed(text: string, title: string): boolean {
		const v = text.trim();
		const up = v.toUpperCase();
		return (
			up === 'USUŃ' ||
			up === 'USUN' ||
			up === 'DELETE' ||
			(title.trim() !== '' && v === title.trim())
		);
	}

	const actionLabel = $derived.by(() => {
		if (!plan) return t('files.remove.confirm');
		if (choice === 'reupload') return t('files.remove.start_reupload');
		if (touchesDisk)
			return t('files.remove.delete_files', {
				count: plan.delete_count,
				size: formatBytes(plan.delete_bytes)
			});
		return t('files.remove.remove_library', { count: plan.items.length });
	});

	async function execute() {
		if (!plan) return;
		busy = true;
		errorKey = '';
		try {
			const result = await removeItems(token, {
				plan: request(),
				plan_id: plan.plan_id,
				confirm: plan.typed_confirmation ? typed : null,
				end_sessions: endSessions
			});
			if (result.kept_items.length > 0) {
				outcome = result;
			} else {
				ondone(result, plan);
			}
		} catch (e) {
			errorKey = filesErrorKey(e);
			if (e instanceof AdminApiError && e.code === 'plan_stale') void load();
		} finally {
			busy = false;
		}
	}

	const problemText = (code: string) => t(`files.problem.${code}`);
</script>

<Modal
	title={choice === 'reupload'
		? t('files.remove.title_reupload', { title: plan?.title ?? '' })
		: t('files.remove.title', { title: plan?.title ?? '' })}
	size="lg"
	{busy}
	{onclose}
	bodyClass="space-y-5"
>
	{#if outcome}
		<!-- A partial result: exactly what could not go. -->
		<div
			class="rounded-xl border border-amber-400/40 bg-amber-500/10 p-3 text-sm"
			role="alert"
			data-testid="remove-partial"
		>
			<p class="font-semibold text-amber-200">
				{t('files.remove.partial', { done: outcome.files_removed, total: outcome.files.length })}
			</p>
			<ul class="mt-2 space-y-1 text-xs">
				{#each outcome.files.filter((f) => !f.ok) as f (f.path)}
					<li class="break-all text-amber-100">
						<span class="font-mono">{f.path}</span>: {t(`files.problem.${f.error ?? 'io_error'}`)}
					</li>
				{/each}
			</ul>
			<p class="mt-2 text-xs text-neutral-300">
				{t('files.remove.partial_kept', { count: outcome.kept_items.length })}
			</p>
		</div>
	{:else}
		<fieldset class="space-y-2">
			<legend class="mb-2 text-sm font-semibold text-neutral-200">{t('files.remove.mode')}</legend>
			{#each [['library', 'files.mode.library', 'files.mode.library_help'], ['disk', 'files.mode.disk', 'files.mode.disk_help'], ['reupload', 'files.mode.reupload', 'files.mode.reupload_help']] as [value, label, help] (value)}
				{@const disabled = value === 'disk' && diskBlocked}
				<label
					class="flex cursor-pointer gap-3 rounded-lg border p-3 {choice === value
						? 'border-gold/60 bg-gold/5'
						: 'border-white/10 hover:border-white/25'} {disabled
						? 'cursor-not-allowed opacity-50'
						: ''}"
				>
					<input
						type="radio"
						name="remove-mode"
						{value}
						bind:group={choice}
						{disabled}
						class="mt-1"
						data-testid="mode-{value}"
					/>
					<span class="min-w-0">
						<span class="block text-sm font-medium text-neutral-100">{t(label)}</span>
						<span class="block text-xs text-neutral-400">{t(help)}</span>
						{#if disabled}<span class="mt-1 block text-xs text-amber-300"
								>{t('files.problem.read_only_storage')} {t('files.problem.read_only_hint')}</span
							>{/if}
					</span>
				</label>
			{/each}
			{#if choice === 'library'}
				<label class="ml-1 flex items-center gap-2 text-xs text-neutral-300">
					<input type="checkbox" bind:checked={excludeFromScan} data-testid="exclude-from-scan" />
					{t('files.remove.exclude_from_scan')}
				</label>
			{/if}
			{#if choice === 'reupload'}
				<div class="ml-6 space-y-2" role="radiogroup" aria-label={t('files.mode.reupload')}>
					<label class="flex gap-2 text-sm text-neutral-200">
						<input
							type="radio"
							name="reupload-kind"
							value="keep"
							bind:group={reuploadKind}
							class="mt-1"
							data-testid="reupload-keep"
						/>
						<span
							><span class="block">{t('files.mode.reupload_keep')}</span><span
								class="block text-xs text-neutral-400">{t('files.mode.reupload_keep_help')}</span
							></span
						>
					</label>
					<label class="flex gap-2 text-sm text-neutral-200 {diskBlocked ? 'opacity-50' : ''}">
						<input
							type="radio"
							name="reupload-kind"
							value="delete"
							bind:group={reuploadKind}
							disabled={diskBlocked}
							class="mt-1"
							data-testid="reupload-delete"
						/>
						<span
							><span class="block">{t('files.mode.reupload_delete')}</span><span
								class="block text-xs text-neutral-400">{t('files.mode.reupload_delete_help')}</span
							></span
						>
					</label>
					<p class="text-xs text-neutral-400">
						{t('files.remove.reupload_window', { days: plan?.reupload_days ?? 7 })}
					</p>
				</div>
			{/if}
		</fieldset>

		<section aria-busy={loading} data-testid="remove-plan">
			<h3 class="mb-2 text-sm font-semibold text-neutral-200">{t('files.remove.plan')}</h3>
			{#if loading && !plan}
				<p class="text-sm text-neutral-400">{t('common.loading')}</p>
			{:else if plan}
				<p class="text-sm text-neutral-300" data-testid="plan-summary">
					{t('files.remove.summary_items', { count: plan.items.length })}{#if plan.seasons > 1}
						· {t('files.remove.summary_seasons', { count: plan.seasons })}{/if}
				</p>
				{#if plan.items.length > 1}
					<ul
						class="mt-2 max-h-32 overflow-auto rounded-lg bg-black/20 p-2 text-xs text-neutral-300"
					>
						{#each plan.items as it (it.id)}
							<li class="truncate">
								{#if it.season != null}{episodeCode(it.season, it.episode)} ·
								{/if}{it.title}
							</li>
						{/each}
					</ul>
				{/if}
				{#if touchesDisk}
					<div class="mt-3">
						<p class="text-xs font-semibold text-neutral-300">{t('files.remove.files_on_disk')}</p>
						<ul
							class="mt-1 max-h-48 space-y-1 overflow-auto rounded-lg bg-black/20 p-2 text-xs"
							data-testid="plan-files"
						>
							{#each plan.files as f (f.path)}
								<li class="flex min-w-0 items-start gap-2">
									<Icon
										name={f.problem && f.problem !== 'file_not_found' ? 'triangle_alert' : 'film'}
										class="mt-0.5 size-3.5 shrink-0 text-neutral-400"
									/>
									<span class="min-w-0 flex-1 font-mono break-all text-neutral-200">{f.path}</span>
									<span class="shrink-0 text-neutral-400"
										>{f.problem ? t(`files.problem.${f.problem}`) : formatBytes(f.size)}</span
									>
								</li>
							{/each}
							{#each plan.companions as c (c.path)}
								<li class="flex min-w-0 items-start gap-2">
									<input
										type="checkbox"
										checked={c.selected}
										disabled={!!c.problem}
										onchange={(e) =>
											toggleCompanion(c.path, !(e.currentTarget as HTMLInputElement).checked)}
										aria-label={c.path}
										class="mt-0.5"
									/>
									<span class="min-w-0 flex-1 font-mono break-all text-neutral-300">{c.path}</span>
									<span class="shrink-0 text-neutral-400"
										>{c.problem ? t(`files.problem.${c.problem}`) : formatBytes(c.size)}</span
									>
								</li>
							{/each}
						</ul>
						{#if plan.folders.length}
							<p class="mt-2 text-xs text-neutral-400">
								{t('files.remove.folders', { count: plan.folders.length })}
							</p>
							<ul class="mt-1 text-xs text-neutral-400">
								{#each plan.folders as d (d)}<li class="font-mono break-all">{d}</li>{/each}
							</ul>
						{/if}
						<p class="mt-2 text-sm font-semibold text-neutral-100" data-testid="plan-total">
							{t('files.remove.total', {
								count: plan.delete_count,
								size: formatBytes(plan.delete_bytes)
							})}
						</p>
					</div>
				{:else}
					<p class="mt-2 text-xs text-neutral-400">
						{choice === 'reupload'
							? t('files.remove.files_stay_reupload')
							: t('files.remove.files_stay')}
					</p>
				{/if}

				{@const impact = plan.impact}
				{#if impact.watching_now || impact.tv_channels || impact.collections || impact.my_list || impact.user_data || impact.game_daily || impact.playlists}
					<ul
						class="mt-3 space-y-1 rounded-lg border border-white/10 p-2 text-xs text-neutral-300"
						data-testid="plan-impact"
					>
						{#if impact.watching_now}
							<li class="text-amber-200">
								{t('files.impact.watching_now', { count: impact.watching_now })}
							</li>
						{/if}
						{#if impact.tv_channels}<li>
								{t('files.impact.tv', { count: impact.tv_channels, entries: impact.tv_entries })}
							</li>{/if}
						{#if impact.collections}<li>
								{t('files.impact.collections', { count: impact.collections })}
							</li>{/if}
						{#if impact.playlists}<li>{t('files.impact.playlists', { count: impact.playlists })}</li>{/if}
						{#if impact.my_list}<li>{t('files.impact.my_list', { count: impact.my_list })}</li>{/if}
						{#if impact.user_data}<li>
								{choice === 'reupload'
									? t('files.impact.user_data_kept', { count: impact.user_data })
									: t('files.impact.user_data', { count: impact.user_data })}
							</li>{/if}
						{#if impact.game_daily}<li>
								{t('files.impact.game_daily', { count: impact.game_daily })}
							</li>{/if}
					</ul>
					{#if impact.watching_now}
						<label class="mt-2 flex items-center gap-2 text-xs text-neutral-200">
							<input type="checkbox" bind:checked={endSessions} data-testid="end-sessions" />
							{t('files.remove.end_sessions')}
						</label>
					{/if}
				{/if}
				{#each plan.problems.filter((p) => !['watching_now', 'file_not_found'].includes(p.code)) as p, i (i)}
					<p class="mt-2 flex items-start gap-2 text-xs text-amber-300" role="note">
						<Icon name="triangle_alert" class="mt-0.5 size-3.5 shrink-0" />{problemText(
							p.code
						)}{#if p.code === 'read_only_storage'}
							{t('files.problem.read_only_hint')}{/if}
					</p>
				{/each}

				{#if plan.typed_confirmation}
					<label class="mt-4 block text-sm text-neutral-200">
						{t('files.remove.type_to_confirm', { title: plan.title })}
						<input
							type="text"
							autocomplete="off"
							bind:value={typed}
							class="mt-1 w-full rounded-md border border-white/15 bg-black/30 px-3 py-2 text-sm text-neutral-100"
							data-testid="typed-confirm"
						/>
					</label>
				{/if}
			{/if}
		</section>
	{/if}
	{#if errorKey}<p class="text-sm text-red-300" role="alert" data-testid="remove-error">
			{t(errorKey)}
		</p>{/if}

	{#snippet footer()}
		<button
			type="button"
			class="rounded-lg px-4 py-2 text-sm text-neutral-300 hover:text-white"
			onclick={onclose}
			disabled={busy}
		>
			{outcome ? t('common.close') : t('files.cancel')}
		</button>
		{#if outcome}
			<button
				type="button"
				class="rounded-lg bg-white/10 px-4 py-2 text-sm text-neutral-100 hover:bg-white/15"
				onclick={() => {
					outcome = null;
					void load();
				}}
			>
				{t('files.remove.retry')}
			</button>
		{:else}
			<button
				type="button"
				class="rounded-lg px-4 py-2 text-sm font-semibold disabled:opacity-40 {touchesDisk ||
				plan?.typed_confirmation
					? 'bg-red-600 text-white hover:bg-red-500'
					: 'bg-gold text-black hover:brightness-110'}"
				disabled={!canConfirm}
				onclick={execute}
				data-testid="remove-confirm"
			>
				{busy ? t('files.remove.working') : actionLabel}
			</button>
		{/if}
	{/snippet}
</Modal>
