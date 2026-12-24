<!--
  Faza 51 — merging duplicates: what stays, what goes over, what people have
  on it, and the files both have. Nothing is done before the preview is on
  screen; the server refuses when anything changed since. No file is touched
  on disk.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { episodeCode, formatBytes } from '$lib/files/api';
	import {
		healthErrorKey,
		merge,
		mergeKindOf,
		previewMerge,
		resolutionLabel,
		shortPath,
		type HealthIssue,
		type MergeOutcome,
		type MergePreview,
		type MergeRequest
	} from './api';

	let {
		token,
		issue,
		onclose,
		ondone
	}: {
		token: string;
		issue: HealthIssue;
		onclose: () => void;
		ondone: (outcome: MergeOutcome) => void;
	} = $props();

	const kind = $derived(mergeKindOf(issue.kind) ?? 'series');
	let target = $state<string | null>(null);
	let secondFile = $state<'version' | 'exclude'>('version');
	let keepFiles = $state<string[]>([]);
	/** Of three or more, some may be another production. */
	let skipped = $state<string[]>([]);
	let preview = $state<MergePreview | null>(null);
	let loading = $state(true);
	let busy = $state(false);
	let errorKey = $state('');
	let seq = 0;

	const request = $derived<MergeRequest>({
		kind,
		target,
		ids: (issue.details.members ?? []).map((m) => m.id).filter((id) => !skipped.includes(id)),
		second_file: secondFile,
		keep_files: keepFiles
	});

	$effect(() => {
		const asked = request;
		const mine = ++seq;
		loading = true;
		previewMerge(token, asked)
			.then((p) => {
				if (mine !== seq) return;
				preview = p;
				errorKey = '';
			})
			.catch((e) => {
				if (mine === seq) errorKey = healthErrorKey(e);
			})
			.finally(() => {
				if (mine === seq) loading = false;
			});
	});

	function keep(files: { item_id: string }[], id: string) {
		keepFiles = [...keepFiles.filter((f) => !files.some((x) => x.item_id === f)), id];
	}

	async function run() {
		if (!preview) return;
		busy = true;
		errorKey = '';
		try {
			ondone(await merge(token, request, preview.plan_id));
		} catch (e) {
			errorKey = healthErrorKey(e);
			busy = false;
			// What changed is worth seeing before trying again.
			if (errorKey.endsWith('plan_stale')) target = preview.target;
		}
	}

	const userData = $derived(
		preview
			? (
					[
						['users', preview.user_data.users],
						['watched', preview.user_data.watched],
						['in_progress', preview.user_data.in_progress],
						['my_list', preview.user_data.my_list],
						['collections', preview.user_data.collections],
						['playlists', preview.user_data.playlists],
						['tv_slots', preview.user_data.tv_slots]
					] as const
				).filter(([, count]) => count > 0)
			: []
	);
</script>

<Modal title={t(`library_health.merge.title_${kind}`)} size="xl" {busy} {onclose}>
	<div class="space-y-5 text-sm text-neutral-200" aria-busy={loading} data-testid="merge-preview">
		{#if preview}
			<fieldset>
				<legend class="font-semibold text-neutral-100">{t('library_health.merge.target')}</legend>
				<p class="mt-0.5 text-xs text-neutral-400">
					{t(`library_health.merge.reason_${preview.target_reason}`)}
				</p>
				<ul class="mt-2 space-y-2">
					{#each preview.members as m (m.id)}
						<li>
							<label
								class="flex cursor-pointer items-start gap-3 rounded-lg border p-3 {preview.target ===
								m.id
									? 'border-gold bg-gold/10'
									: 'border-white/10 hover:border-white/30'}"
							>
								<input
									type="radio"
									name="merge-target"
									class="mt-1 accent-gold"
									checked={preview.target === m.id}
									disabled={busy}
									onchange={() => (target = m.id)}
								/>
								{#if m.item_id}
									<img
										src="/api/media/{m.item_id}/poster?w=342"
										alt=""
										class="h-16 w-11 shrink-0 rounded bg-white/5 object-cover"
										onerror={(e) =>
											((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')}
									/>
								{/if}
								<span class="min-w-0 flex-1">
									<span class="font-medium text-neutral-100">
										{m.title}{m.year ? ` (${m.year})` : ''}
									</span>
									<span class="mt-0.5 flex flex-wrap gap-x-2 text-xs text-neutral-400">
										{#if kind === 'series'}
											<span>{t('library_health.merge.episodes', { count: m.episodes })}</span>
											<span>
												{t('library_health.merge.seasons', { list: m.seasons.join(', ') })}
											</span>
										{:else}
											{#if m.height}<span>{resolutionLabel(m.height)}</span>{/if}
											{#if m.size}<span>{formatBytes(m.size)}</span>{/if}
										{/if}
										<span>
											{t('library_health.merge.added', {
												date: new Date(m.added_at).toLocaleDateString()
											})}
										</span>
										{#if m.edited}<span class="text-gold">
												{t('library_health.merge.edited')}
											</span>{/if}
									</span>
									{#if m.path}<span
											class="mt-0.5 block font-mono text-xs break-all text-neutral-500"
										>
											{m.path}
										</span>{/if}
								</span>
							</label>
							{#if preview.members.length > 2 && preview.target !== m.id}
								<button
									type="button"
									class="mt-1 text-xs text-neutral-400 underline hover:text-gold disabled:opacity-50"
									disabled={busy}
									onclick={() => (skipped = [...skipped, m.id])}
									data-testid="merge-skip"
								>
									{t('library_health.merge.skip')}
								</button>
							{/if}
						</li>
					{/each}
				</ul>
				{#each (issue.details.members ?? []).filter((m) => skipped.includes(m.id)) as m (m.id)}
					<p class="mt-2 text-xs text-neutral-400">
						{m.title}{m.year ? ` (${m.year})` : ''}
						<button
							type="button"
							class="ml-1 underline hover:text-gold disabled:opacity-50"
							disabled={busy}
							onclick={() => (skipped = skipped.filter((s) => s !== m.id))}
						>
							{t('library_health.merge.unskip')}
						</button>
					</p>
				{/each}
			</fieldset>

			<section>
				<h3 class="font-semibold text-neutral-100">{t('library_health.merge.what')}</h3>
				<ul class="mt-1 list-disc space-y-1 pl-5 text-neutral-300">
					{#if kind === 'series'}
						<li>{t('library_health.merge.moved', { count: preview.moved_episodes })}</li>
					{/if}
					{#if preview.conflict_count > 0 && kind === 'series'}
						<li>{t('library_health.merge.conflicts', { count: preview.conflict_count })}</li>
					{/if}
					{#each userData as [name, count] (name)}
						<li>{t(`library_health.merge.data_${name}`, { count })}</li>
					{/each}
					<li>{t('library_health.merge.files_stay')}</li>
				</ul>
			</section>

			{#if preview.conflict_count > 0}
				<fieldset>
					<legend class="font-semibold text-neutral-100">
						{t('library_health.merge.second_file')}
					</legend>
					<div class="mt-1 space-y-1">
						{#each ['version', 'exclude'] as const as rule (rule)}
							<label class="flex items-start gap-2">
								<input
									type="radio"
									name="second-file"
									class="mt-1 accent-gold"
									bind:group={secondFile}
									value={rule}
									disabled={busy}
								/>
								<span>
									{t(`library_health.merge.rule_${rule}`)}
									<span class="block text-xs text-neutral-400">
										{t(`library_health.merge.rule_${rule}_hint`)}
									</span>
								</span>
							</label>
						{/each}
					</div>
					{#if kind === 'series'}
						<details class="mt-3 rounded-lg border border-white/10 p-3">
							<summary class="cursor-pointer text-neutral-200">
								{t('library_health.merge.choose_files', { count: preview.conflict_count })}
							</summary>
							<ul class="mt-2 max-h-72 space-y-3 overflow-y-auto pr-1">
								{#each preview.conflicts as c (`${c.season}-${c.episode}`)}
									<li>
										<p class="text-xs font-semibold text-neutral-300">
											{episodeCode(c.season, c.episode)}
										</p>
										{#each c.files as f (f.item_id)}
											<label class="mt-1 flex items-start gap-2 text-xs">
												<input
													type="radio"
													name="keep-{c.season}-{c.episode}"
													class="mt-0.5 accent-gold"
													checked={c.keep === f.item_id}
													disabled={busy}
													onchange={() => keep(c.files, f.item_id)}
												/>
												<span class="min-w-0" title={f.path}>
													<span class="font-mono break-all">{shortPath(f.path)}</span>
													<span class="text-neutral-400">
														{[resolutionLabel(f.height), f.codec, f.size ? formatBytes(f.size) : '']
															.filter(Boolean)
															.join(' · ')}
													</span>
												</span>
											</label>
										{/each}
									</li>
								{/each}
							</ul>
						</details>
					{/if}
				</fieldset>
			{/if}

			<p
				class="flex items-start gap-2 rounded-lg border p-3 text-xs {preview.reversible
					? 'border-white/10 text-neutral-300'
					: 'border-amber-400/40 bg-amber-400/10 text-amber-200'}"
				data-testid="merge-reversible"
			>
				<Icon name={preview.reversible ? 'info' : 'triangle_alert'} class="mt-px size-4 shrink-0" />
				{t(
					preview.reversible
						? 'library_health.merge.reversible'
						: 'library_health.merge.irreversible'
				)}
			</p>
		{:else if loading}
			<p class="text-neutral-400">{t('common.loading')}</p>
		{/if}
		{#if errorKey}<p role="alert" class="text-red-300">{t(errorKey)}</p>{/if}
	</div>
	{#snippet footer()}
		<div class="flex justify-end gap-2">
			<button
				type="button"
				class="rounded-lg px-4 py-2 text-sm text-neutral-300 hover:text-white disabled:opacity-50"
				disabled={busy}
				onclick={onclose}
			>
				{t('files.cancel')}
			</button>
			<button
				type="button"
				class="rounded-lg bg-gold px-4 py-2 text-sm font-semibold text-black hover:bg-gold-dim disabled:opacity-50"
				disabled={busy || loading || !preview}
				onclick={run}
				data-testid="merge-confirm"
			>
				{busy ? t('library_health.merge.running') : t('library_health.merge.confirm')}
			</button>
		</div>
	{/snippet}
</Modal>
