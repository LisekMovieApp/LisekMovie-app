<!--
  Faza 51 — "Scal wszystkie pewne duplikaty": the whole list first, each one
  can be left out, a copy of the database before anything (or, where none
  can be made, the administrator's word that none is wanted), then what came
  of each.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import { episodeCode } from '$lib/files/api';
	import {
		fetchIssues,
		healthErrorKey,
		mergeAll,
		type HealthIssue,
		type MergeAllOutcome
	} from './api';

	let {
		token,
		canBackUp,
		onclose,
		ondone
	}: {
		token: string;
		canBackUp: boolean;
		onclose: () => void;
		ondone: () => void;
	} = $props();

	/** For the Docker installation, where the server has no pg_dump of its own. */
	const DUMP =
		'docker compose exec -T postgres pg_dump --no-owner --no-privileges -U lisekmovie lisekmovie | gzip > lisek-baza.sql.gz';

	let issues = $state<HealthIssue[]>([]);
	let skipped = $state<string[]>([]);
	let secondFile = $state<'version' | 'exclude'>('version');
	let withoutBackup = $state(false);
	/** The server has pg_dump, but the copy did not succeed: another word is needed. */
	let backupFailed = $state(false);
	const backed = $derived(canBackUp && !backupFailed);
	let loading = $state(true);
	let busy = $state(false);
	let errorKey = $state('');
	let outcome = $state<MergeAllOutcome | null>(null);

	onMount(async () => {
		try {
			// The surest come first; at most 500 are merged at a time.
			const found: HealthIssue[] = [];
			for (let offset = 0; offset < 500; offset += 200) {
				const page = await fetchIssues(token, { group: 'duplicates', limit: 200, offset });
				found.push(...page.issues);
				if (offset + 200 >= page.total) break;
			}
			issues = found.filter((i) => i.confidence === 'high' && i.kind !== 'same_file').slice(0, 500);
		} catch (e) {
			errorKey = healthErrorKey(e);
		} finally {
			loading = false;
		}
	});

	const chosen = $derived(issues.filter((i) => !skipped.includes(i.id)));

	async function run() {
		busy = true;
		errorKey = '';
		try {
			outcome = await mergeAll(token, {
				ids: chosen.map((i) => i.id),
				second_file: secondFile,
				without_backup: withoutBackup
			});
			ondone();
		} catch (e) {
			errorKey = healthErrorKey(e);
			if (errorKey.endsWith('.backup_failed')) backupFailed = true;
		} finally {
			busy = false;
		}
	}
</script>

<Modal title={t('library_health.merge_all.title')} size="xl" {busy} {onclose}>
	<div class="space-y-4 text-sm text-neutral-200" aria-busy={loading || busy}>
		{#if outcome}
			<p
				class="flex items-center gap-2 text-emerald-300"
				role="status"
				data-testid="merge-all-done"
			>
				<Icon name="check" class="size-4" />{t('library_health.merge_all.done', {
					count: outcome.merged
				})}
			</p>
			{#if outcome.backup}<p class="text-xs text-neutral-400">
					{t('library_health.merge_all.backup_file', { file: outcome.backup })}
				</p>{/if}
			{#if outcome.results.some((r) => !r.ok)}
				<ul class="space-y-1 text-amber-200">
					{#each outcome.results.filter((r) => !r.ok) as r (r.issue_id)}
						<li>{r.title}: {t(`library_health.error.${r.error ?? 'failed'}`)}</li>
					{/each}
				</ul>
			{/if}
		{:else}
			<p class="text-neutral-300">{t('library_health.merge_all.hint')}</p>
			{#if loading}
				<p class="text-neutral-400">{t('common.loading')}</p>
			{:else}
				<ul
					class="max-h-80 divide-y divide-white/5 overflow-y-auto rounded-lg border border-white/10"
				>
					{#each issues as i (i.id)}
						<li class="px-3 py-2">
							<label class="flex items-start gap-2">
								<input
									type="checkbox"
									class="mt-1 accent-gold"
									checked={!skipped.includes(i.id)}
									disabled={busy}
									onchange={(e) =>
										(skipped = (e.currentTarget as HTMLInputElement).checked
											? skipped.filter((s) => s !== i.id)
											: [...skipped, i.id])}
								/>
								<span class="min-w-0">
									<span class="font-medium text-neutral-100">
										{i.title}{i.kind === 'duplicate_episode'
											? ` · ${episodeCode(i.details.season, i.details.episode)}`
											: ''}
									</span>
									<span class="block text-xs text-neutral-400">
										{(i.details.members ?? [])
											.map((m) =>
												i.kind === 'duplicate_series'
													? `${m.title} (${t('library_health.merge.episodes', { count: m.files })})`
													: (m.path?.split(/[\\/]/).pop() ?? m.title)
											)
											.join(' + ')}
									</span>
								</span>
							</label>
						</li>
					{/each}
				</ul>
				<div class="space-y-1">
					<p class="font-semibold text-neutral-100">{t('library_health.merge.second_file')}</p>
					{#each ['version', 'exclude'] as const as rule (rule)}
						<label class="flex items-start gap-2">
							<input
								type="radio"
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
				{#if backed}
					<p class="flex items-start gap-2 text-xs text-neutral-300">
						<Icon name="shield_check" class="mt-px size-4 shrink-0 text-emerald-300" />{t(
							'library_health.merge_all.backup_made'
						)}
					</p>
				{:else}
					<div
						class="rounded-lg border border-amber-400/40 bg-amber-400/10 p-3 text-xs text-amber-200"
						data-testid="no-backup"
					>
						<p class="flex items-start gap-2">
							<Icon name="triangle_alert" class="mt-px size-4 shrink-0" />{t(
								'library_health.merge_all.no_backup'
							)}
						</p>
						<code class="mt-2 block rounded bg-black/40 p-2 font-mono break-all select-all">
							{DUMP}
						</code>
						<label class="mt-2 flex items-center gap-2 text-sm">
							<input
								type="checkbox"
								class="accent-gold"
								bind:checked={withoutBackup}
								disabled={busy}
							/>
							{t('library_health.merge_all.without_backup')}
						</label>
					</div>
				{/if}
			{/if}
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
				{t(outcome ? 'library_health.close' : 'files.cancel')}
			</button>
			{#if !outcome}
				<button
					type="button"
					class="rounded-lg bg-gold px-4 py-2 text-sm font-semibold text-black hover:bg-gold-dim disabled:opacity-50"
					disabled={busy || loading || chosen.length === 0 || (!backed && !withoutBackup)}
					onclick={run}
					data-testid="merge-all-confirm"
				>
					{busy
						? t('library_health.merge.running')
						: t('library_health.merge_all.confirm', { count: chosen.length })}
				</button>
			{/if}
		</div>
	{/snippet}
</Modal>
