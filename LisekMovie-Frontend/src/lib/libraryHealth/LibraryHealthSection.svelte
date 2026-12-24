<!--
  Faza 51 — "Problemy z biblioteką" in Ostrzeżenia: duplicates, titles
  nothing recognised, missing pictures, files that cannot be read, odd names.
  One card per group with its counter; its list loads when it is opened. The
  server looks after every scan and on "Sprawdź ponownie"; what is repaired
  disappears by itself, what is hidden stays hidden (and can be shown again).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import FixMatchModal from '$lib/components/FixMatchModal.svelte';
	import MediaItemEditorModal from '$lib/components/MediaItemEditorModal.svelte';
	import { fetchProviders, type ProviderConfig } from '$lib/admin/providers';
	import { fetchLibraries, type Library } from '$lib/admin/libraries';
	import { safeCall } from '$lib/util/dispose';
	import IssueRow from './IssueRow.svelte';
	import MergeModal from './MergeModal.svelte';
	import MergeAllModal from './MergeAllModal.svelte';
	import {
		fetchHealth,
		fetchHealthSettings,
		fetchIssues,
		fetchMergeLog,
		HEALTH_GROUPS,
		healthErrorKey,
		mergeKindOf,
		recheck,
		saveHealthSettings,
		setIgnored,
		type HealthGroup,
		type HealthIssue,
		type HealthOverview,
		type HealthPage,
		type HealthSettings,
		type MergeLogEntry
	} from './api';

	let { token, onchange }: { token: string; onchange?: () => void } = $props();

	/** The hidden ones are one list, next to the groups. */
	type ListId = HealthGroup | 'ignored';
	const PAGE = 50;

	let overview = $state<HealthOverview | null>(null);
	let loading = $state(true);
	let errorKey = $state('');
	let message = $state('');
	let busy = $state(false);
	let open = $state<ListId[]>([]);
	let lists = $state<Partial<Record<ListId, HealthPage>>>({});
	let listErrors = $state<Partial<Record<ListId, string>>>({});
	let selected = $state<string[]>([]);
	let libraries = $state<Library[]>([]);
	let library = $state('');
	let query = $state('');
	let providers = $state<ProviderConfig[]>([]);

	let merging = $state<HealthIssue | null>(null);
	let mergingAll = $state(false);
	let fixing = $state<HealthIssue | null>(null);
	let editing = $state<HealthIssue | null>(null);
	let settings = $state<HealthSettings | null>(null);
	let log = $state<MergeLogEntry[] | null>(null);

	const checking = $derived(overview?.check.running ?? false);

	async function loadOverview() {
		try {
			const before = checking;
			overview = await fetchHealth(token);
			errorKey = '';
			// A check that has just ended: the lists on screen are old.
			if (before && !overview.check.running) {
				await Promise.all(open.map((id) => loadList(id)));
				onchange?.();
			}
		} catch (e) {
			errorKey = healthErrorKey(e);
		} finally {
			loading = false;
		}
	}

	async function loadList(id: ListId, more = false) {
		const have = more ? (lists[id]?.issues ?? []) : [];
		const asked = `${library}\n${query}`;
		try {
			const page = await fetchIssues(token, {
				...(id === 'ignored' ? { status: 'ignored' as const } : { group: id }),
				libraryId: library || undefined,
				search: query,
				limit: more ? PAGE : Math.max(PAGE, Math.min(200, lists[id]?.issues.length ?? 0)),
				offset: have.length
			});
			// Typed on since: a newer answer is on its way.
			if (asked !== `${library}\n${query}`) return;
			const known = new Set(have.map((i) => i.id));
			lists[id] = {
				issues: [...have, ...page.issues.filter((i) => !known.has(i.id))],
				total: page.total
			};
			listErrors[id] = undefined;
		} catch (e) {
			listErrors[id] = healthErrorKey(e);
		}
	}

	function toggle(id: ListId) {
		if (open.includes(id)) {
			open = open.filter((o) => o !== id);
			const gone = new Set((lists[id]?.issues ?? []).map((i) => i.id));
			selected = selected.filter((s) => !gone.has(s));
		} else {
			open = [...open, id];
			void loadList(id);
		}
	}

	onMount(() => {
		void loadOverview().then(() => {
			// The first group with something in it is open from the start.
			const first = HEALTH_GROUPS.find((g) => (overview?.groups[g.id] ?? 0) > 0);
			if (first && open.length === 0) toggle(first.id);
		});
		fetchLibraries(token)
			.then(
				(all) =>
					(libraries = all.filter((l) =>
						['movies', 'tv_shows', 'concerts'].includes(l.library_type)
					))
			)
			.catch(() => {});
		const timer = setInterval(() => {
			if (checking) void loadOverview();
		}, 1500);
		return () => safeCall('library health timer', () => clearInterval(timer));
	});

	let typing: ReturnType<typeof setTimeout> | undefined;
	function refilter(wait = 0) {
		clearTimeout(typing);
		typing = setTimeout(() => {
			selected = [];
			for (const id of open) void loadList(id);
		}, wait);
	}

	async function refresh() {
		await loadOverview();
		await Promise.all(open.map((id) => loadList(id)));
		onchange?.();
	}

	/** Runs one change, says what came of it, and shows the lists as they are now. */
	async function change(work: () => Promise<string>) {
		busy = true;
		message = '';
		try {
			message = await work();
			await refresh();
		} catch (e) {
			message = t(healthErrorKey(e));
		} finally {
			busy = false;
		}
	}

	const hide = (ids: string[], on = true) =>
		change(async () => {
			let changed = 0;
			for (let n = 0; n < ids.length; n += 500)
				changed += (await setIgnored(token, ids.slice(n, n + 500), on)).changed;
			selected = selected.filter((s) => !ids.includes(s));
			return t(on ? 'library_health.done.hidden' : 'library_health.done.shown', { count: changed });
		});

	const check = (body: { library_id?: string; item_ids?: string[] } = {}) =>
		change(async () => {
			const started = await recheck(token, body);
			if (overview) overview.check = started;
			return '';
		});

	async function edit(issue: HealthIssue) {
		try {
			if (!providers.length) providers = await fetchProviders(token);
		} catch {
			// The editor works without the provider list.
		}
		editing = issue;
	}

	async function openSettings() {
		try {
			settings = await fetchHealthSettings(token);
		} catch (e) {
			message = t(healthErrorKey(e));
		}
	}

	async function saveSettings() {
		const wanted = settings;
		if (!wanted) return;
		await change(async () => {
			await saveHealthSettings(token, wanted);
			settings = null;
			await recheck(token).catch(() => {});
			return t('library_health.done.settings');
		});
	}

	function loadLog() {
		fetchMergeLog(token)
			.then((entries) => (log = entries))
			.catch((e) => (message = t(healthErrorKey(e))));
	}

	const button =
		'inline-flex items-center gap-1 rounded-md border border-white/15 px-2 py-1 text-xs text-neutral-200 hover:border-gold hover:text-gold disabled:opacity-50';
	const field = 'rounded-md border border-white/15 bg-black/30 px-2 py-1 text-sm';
	const total = $derived(
		overview ? Object.values(overview.groups).reduce((sum, count) => sum + count, 0) : 0
	);
</script>

{#snippet list(id: ListId)}
	{@const page = lists[id]}
	{#if listErrors[id]}
		<p class="py-3 text-sm text-red-300" role="alert">
			{t(listErrors[id] ?? '')}
			<button type="button" class="underline" onclick={() => loadList(id)}>
				{t('common.retry')}
			</button>
		</p>
	{:else if !page}
		<p class="py-3 text-sm text-neutral-400">{t('common.loading')}</p>
	{:else if !page.issues.length}
		<p class="py-3 text-sm text-neutral-400">
			{t(library || query ? 'library_health.none_filtered' : 'library_health.none_here')}
		</p>
	{:else}
		<ul class="divide-y divide-white/5" data-testid="health-list-{id}">
			{#each page.issues as issue (issue.id)}
				<IssueRow
					{issue}
					selected={selected.includes(issue.id)}
					onselect={(on) =>
						(selected = on ? [...selected, issue.id] : selected.filter((s) => s !== issue.id))}
				>
					{#snippet actions()}
						{#if id === 'ignored'}
							<button
								type="button"
								class={button}
								disabled={busy}
								onclick={() => hide([issue.id], false)}
							>
								<Icon name="undo" class="size-3.5" />{t('library_health.action.show')}
							</button>
						{:else}
							{#if mergeKindOf(issue.kind)}
								<button
									type="button"
									class="{button} border-gold/60 text-gold"
									disabled={busy}
									onclick={() => (merging = issue)}
									data-testid="merge"
								>
									{t('library_health.action.merge')}
								</button>
							{:else if issue.kind === 'unmatched' || issue.kind === 'doubtful_match'}
								<button
									type="button"
									class={button}
									disabled={busy}
									onclick={() => (fixing = issue)}
								>
									{t('library_health.action.match')}
								</button>
								<button type="button" class={button} disabled={busy} onclick={() => edit(issue)}>
									{t('library_health.action.edit_title')}
								</button>
							{:else if issue.kind === 'missing_artwork'}
								<button type="button" class={button} disabled={busy} onclick={() => edit(issue)}>
									{t('library_health.action.artwork')}
								</button>
							{:else if id === 'read_errors' && issue.item_id}
								<button
									type="button"
									class={button}
									disabled={busy || checking}
									onclick={() =>
										check({ library_id: issue.library_id, item_ids: [issue.item_id ?? ''] })}
								>
									{t('library_health.action.read_again')}
								</button>
							{/if}
							<button
								type="button"
								class={button}
								disabled={busy}
								onclick={() => hide([issue.id])}
								data-testid="hide"
							>
								{t(
									mergeKindOf(issue.kind)
										? 'library_health.action.not_duplicate'
										: 'library_health.action.hide'
								)}
							</button>
						{/if}
					{/snippet}
				</IssueRow>
			{/each}
		</ul>
		{#if page.issues.length < page.total}
			<button type="button" class="{button} my-2" onclick={() => loadList(id, true)}>
				{t('library_health.more', { n: page.total - page.issues.length })}
			</button>
		{/if}
	{/if}
{/snippet}

<section
	class="rounded-xl border border-white/10 bg-surface/60 p-4"
	data-testid="library-health"
	aria-busy={loading || checking}
>
	<div class="flex flex-wrap items-center justify-between gap-3">
		<h2 class="flex items-center gap-2 text-lg font-semibold text-neutral-100">
			<Icon name="library" class="size-5 text-gold" />{t('library_health.title')}
			{#if overview?.open}<span
					class="rounded-full bg-amber-500/20 px-2 text-xs text-amber-200"
					data-testid="health-open"
				>
					{overview.open}
				</span>{/if}
		</h2>
		<div class="flex flex-wrap items-center gap-2">
			{#if checking && overview}
				<span class="text-xs text-neutral-300" role="status" data-testid="health-progress">
					{t('library_health.checking', {
						done: overview.check.done,
						total: overview.check.total
					})}
				</span>
			{:else}
				<button
					type="button"
					class={button}
					disabled={busy || loading}
					onclick={() => check(library ? { library_id: library } : {})}
					data-testid="health-recheck"
				>
					<Icon name="refresh" class="size-3.5" />{t('library_health.recheck')}
				</button>
			{/if}
			<button
				type="button"
				class={button}
				onclick={openSettings}
				aria-label={t('library_health.settings.title')}
				title={t('library_health.settings.title')}
				data-testid="health-settings"
			>
				<Icon name="settings" class="size-3.5" />
			</button>
		</div>
	</div>
	<p class="mt-1 text-xs text-neutral-400">
		{t('library_health.hint')}
		{#if overview?.check.finished_at}{t('library_health.checked_at', {
				time: new Date(overview.check.finished_at).toLocaleString()
			})}{/if}
	</p>

	{#if loading}
		<p class="mt-4 text-sm text-neutral-400">{t('common.loading')}</p>
	{:else if errorKey && !overview}
		<p class="mt-4 text-sm text-red-300" role="alert">
			{t(errorKey)}
			<button type="button" class="underline" onclick={loadOverview}>{t('common.retry')}</button>
		</p>
	{:else if overview}
		{#if overview.certain_duplicates > 0}
			<div
				class="mt-3 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-gold/40 bg-gold/10 p-3 text-sm text-neutral-100"
			>
				<span class="min-w-0 flex-1">{t('library_health.merge_all.banner')}</span>
				<button
					type="button"
					class="rounded-md bg-gold px-3 py-1.5 text-sm font-medium text-black hover:bg-gold-dim disabled:opacity-50"
					disabled={busy || checking}
					onclick={() => (mergingAll = true)}
					data-testid="merge-all"
				>
					{t('library_health.merge_all.button', { count: overview.certain_duplicates })}
				</button>
			</div>
		{/if}
		{#if total === 0 && overview.ignored === 0}
			<p class="mt-4 flex items-center gap-2 text-sm text-neutral-400" data-testid="health-none">
				<Icon name="check" class="size-4 text-emerald-300" />{t('library_health.none')}
			</p>
		{:else}
			<div class="mt-4 flex flex-wrap items-center gap-2">
				<input
					type="search"
					bind:value={query}
					oninput={() => refilter(300)}
					maxlength="200"
					placeholder={t('library_health.search')}
					aria-label={t('library_health.search')}
					class="min-w-0 flex-1 {field}"
				/>
				<select
					bind:value={library}
					onchange={() => refilter()}
					aria-label={t('files.missing.library')}
					class={field}
				>
					<option value="">{t('files.missing.all_libraries')}</option>
					{#each libraries as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
				</select>
			</div>
			{#if selected.length}
				<div
					class="mt-3 flex flex-wrap items-center gap-2 rounded-lg bg-white/5 p-2 text-xs"
					data-testid="health-bulk"
				>
					<span class="text-neutral-300">
						{t('files.missing.selected', { count: selected.length })}
					</span>
					<button type="button" class={button} disabled={busy} onclick={() => hide([...selected])}>
						{t('library_health.action.hide')}
					</button>
					<button type="button" class={button} onclick={() => (selected = [])}>
						{t('files.cancel')}
					</button>
				</div>
			{/if}
			<div class="mt-3 space-y-2">
				{#each HEALTH_GROUPS as g (g.id)}
					{@const count = overview.groups[g.id] ?? 0}
					<div class="rounded-lg border border-white/10 bg-black/20" data-group={g.id}>
						<button
							type="button"
							class="flex w-full items-center gap-3 rounded-lg p-3 text-left focus-visible:outline-2 focus-visible:outline-gold"
							aria-expanded={open.includes(g.id)}
							onclick={() => toggle(g.id)}
						>
							<Icon
								name={g.icon}
								class="size-5 shrink-0 {count ? 'text-gold' : 'text-neutral-500'}"
							/>
							<span class="min-w-0 flex-1">
								<span class="block text-sm font-medium text-neutral-100">
									{t(`library_health.group.${g.id}`)}
								</span>
								<span class="block text-xs text-neutral-400">
									{t(`library_health.group_hint.${g.id}`)}
								</span>
							</span>
							<span
								class="shrink-0 rounded-full px-2 text-xs {count
									? 'bg-amber-500/20 text-amber-200'
									: 'bg-white/5 text-neutral-400'}"
								data-count
							>
								{count}
							</span>
							<Icon
								name={open.includes(g.id) ? 'chevron_up' : 'chevron_down'}
								class="size-4 shrink-0 text-neutral-400"
							/>
						</button>
						{#if open.includes(g.id)}
							<div class="border-t border-white/5 px-3">{@render list(g.id)}</div>
						{/if}
					</div>
				{/each}
				{#if overview.ignored > 0 || open.includes('ignored')}
					<div class="rounded-lg border border-white/10 bg-black/20" data-group="ignored">
						<button
							type="button"
							class="flex w-full items-center gap-3 rounded-lg p-3 text-left text-sm text-neutral-300 focus-visible:outline-2 focus-visible:outline-gold"
							aria-expanded={open.includes('ignored')}
							onclick={() => toggle('ignored')}
						>
							<Icon name="bell_off" class="size-5 shrink-0 text-neutral-500" />
							<span class="flex-1">{t('library_health.ignored')}</span>
							<span class="rounded-full bg-white/5 px-2 text-xs text-neutral-400">
								{overview.ignored}
							</span>
							<Icon
								name={open.includes('ignored') ? 'chevron_up' : 'chevron_down'}
								class="size-4 shrink-0 text-neutral-400"
							/>
						</button>
						{#if open.includes('ignored')}
							<div class="border-t border-white/5 px-3">{@render list('ignored')}</div>
						{/if}
					</div>
				{/if}
			</div>
		{/if}
		<details
			class="mt-3 text-sm text-neutral-300"
			ontoggle={(e) => (e.currentTarget as HTMLDetailsElement).open && loadLog()}
			data-testid="merge-log"
		>
			<summary class="cursor-pointer text-xs text-neutral-400 hover:text-neutral-200">
				{t('library_health.log.title')}
			</summary>
			{#if log && !log.length}
				<p class="mt-2 text-xs text-neutral-400">{t('library_health.log.empty')}</p>
			{:else if log}
				<ul class="mt-2 max-h-72 space-y-1 overflow-y-auto text-xs">
					{#each log as entry (entry.id)}
						<li>
							<span class="text-neutral-500">{new Date(entry.created_at).toLocaleString()}</span>
							{entry.source_titles.join(', ')}
							<Icon name="chevron_right" class="inline size-3 text-neutral-500" />
							<span class="text-neutral-100">{entry.target_title}</span>
							<span class="text-neutral-500">
								({entry.merged_by_name}{entry.backup ? `, ${entry.backup}` : ''})
							</span>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="mt-2 text-xs text-neutral-400">{t('common.loading')}</p>
			{/if}
		</details>
	{/if}
	{#if message}<p class="mt-3 text-sm text-gold" role="status" data-testid="health-message">
			{message}
		</p>{/if}
</section>

{#if merging}
	<MergeModal
		{token}
		issue={merging}
		onclose={() => (merging = null)}
		ondone={(outcome) => {
			merging = null;
			message = t('library_health.done.merged', { title: outcome.title });
			void refresh();
		}}
	/>
{/if}
{#if mergingAll}
	<MergeAllModal
		{token}
		canBackUp={overview?.can_back_up ?? false}
		onclose={() => (mergingAll = false)}
		ondone={() => void refresh()}
	/>
{/if}
{#if fixing?.item_id}
	{@const issue = fixing}
	<FixMatchModal
		itemId={issue.item_id ?? ''}
		kind={issue.details.series ? 'series' : 'movie'}
		title={issue.details.asked_title ?? issue.title}
		year={issue.details.year ?? null}
		onClose={() => (fixing = null)}
		onIdentified={() => {
			fixing = null;
			void check({ library_id: issue.library_id });
		}}
	/>
{/if}
{#if editing?.item_id}
	{@const issue = editing}
	<MediaItemEditorModal
		itemId={issue.item_id ?? ''}
		{providers}
		scope={issue.details.series ? 'series' : 'item'}
		onClose={() => (editing = null)}
		onSaved={() => {
			editing = null;
			void check({ library_id: issue.library_id });
		}}
	/>
{/if}
{#if settings}
	{@const s = settings}
	<Modal
		title={t('library_health.settings.title')}
		size="md"
		{busy}
		onclose={() => (settings = null)}
		onsubmit={(e) => {
			e.preventDefault();
			void saveSettings();
		}}
	>
		<div class="space-y-3 text-sm text-neutral-200">
			{#each ['provider_titles', 'all_artwork', 'numbering_gaps'] as const as name (name)}
				<label class="flex items-start gap-2">
					<input type="checkbox" class="mt-1 accent-gold" bind:checked={s[name]} />
					<span>
						{t(`library_health.settings.${name}`)}
						<span class="block text-xs text-neutral-400">
							{t(`library_health.settings.${name}_hint`)}
						</span>
					</span>
				</label>
			{/each}
			<label class="flex flex-wrap items-center gap-2">
				<span>{t('library_health.settings.decode_warnings')}</span>
				<input
					type="number"
					min="1"
					max="1000000"
					class="w-28 {field}"
					bind:value={s.decode_warnings}
				/>
			</label>
		</div>
		{#snippet footer()}
			<div class="flex justify-end gap-2">
				<button
					type="button"
					class="rounded-lg px-4 py-2 text-sm text-neutral-300 hover:text-white"
					onclick={() => (settings = null)}
				>
					{t('files.cancel')}
				</button>
				<button
					type="submit"
					class="rounded-lg bg-gold px-4 py-2 text-sm font-semibold text-black hover:bg-gold-dim disabled:opacity-50"
					disabled={busy}
				>
					{t('library_health.settings.save')}
				</button>
			</div>
		{/snippet}
	</Modal>
{/if}
