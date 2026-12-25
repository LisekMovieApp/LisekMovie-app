<!--
  Faza 45 — the update check in the "Serwer" tile, in three states that never
  mix: up to date (verified with GitHub), an update (how many commits or which
  release, what changed, how to update), could not check (why, and what to do).
  No data is never "up to date".

  - "Sprawdź aktualizacje" always asks GitHub through the server (within 10 s
    the server returns the same answer, marked).
  - "Szczegóły sprawdzania": what was compared, which API address, HTTP code,
    rate limit, the installation; "Kopiuj szczegóły" for a bug report.
  - Settings: daily check, source (auto/releases/commits), branch, channel,
    GitHub token (write-only: the panel only knows that one is saved).
  - An update is never started from here: the commands are shown to copy.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import {
		checkUpdates,
		errorKey,
		saveUpdateSettings,
		type ServerInfo,
		type UpdateSettings,
		type UpdateSettingsBody,
		type UpdateStatus
	} from './api';
	import { detailsText, targetOf, updateCommands } from './updates';
	import { AdminApiError } from '../api';

	let {
		info,
		token,
		update,
		onstatus
	}: {
		info: ServerInfo;
		token: string;
		update: UpdateStatus | null;
		onstatus: (status: UpdateStatus) => void;
	} = $props();

	let checking = $state(false);
	let saving = $state(false);
	let message = $state('');
	let messageIsError = $state(false);
	let showCommands = $state(false);
	let copied = $state<'' | 'commands' | 'details'>('');
	let newToken = $state('');
	let branchDraft = $state<string | null>(null);

	/** The answer of the last save (the server's view, also when `info` is not reactive). */
	let saved = $state<UpdateSettings | null>(null);
	const settings = $derived(saved ?? info.update_settings);
	const build = $derived(info.build);
	const install = $derived(info.installation);
	const branchValue = $derived(branchDraft ?? settings.branch ?? '');
	const commands = $derived(updateCommands(install, targetOf(update)));
	const autoMode = $derived(
		install.kind === 'release' || install.kind === 'deb' ? 'releases' : 'commits'
	);
	const effectiveMode = $derived(
		settings.source === 'auto' ? autoMode : (settings.source as 'releases' | 'commits')
	);
	const branchShown = $derived(
		update?.details.branch ?? (settings.branch || build.branch || 'main')
	);

	const time = (iso: string | null | undefined) =>
		iso ? new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) : '';
	const when = (iso: string | null | undefined) => (iso ? new Date(iso).toLocaleString() : '');
	const day = (iso: string | null | undefined) => (iso ? new Date(iso).toLocaleDateString() : '');

	function say(text: string, error = false) {
		message = text;
		messageIsError = error;
	}

	async function check() {
		checking = true;
		say('');
		try {
			onstatus(await checkUpdates(token));
		} catch (e) {
			say(t(errorKey(e)), true);
		} finally {
			checking = false;
		}
	}

	async function save(patch: Partial<UpdateSettingsBody>) {
		saving = true;
		say('');
		try {
			const body: UpdateSettingsBody = {
				check: settings.check,
				channel: settings.channel,
				source: settings.source,
				branch: settings.branch ?? null,
				...patch
			};
			saved = await saveUpdateSettings(token, body);
			info.update_settings = saved;
			branchDraft = null;
			if (patch.token !== undefined) newToken = '';
			say(t('dashboard.server.saved'));
		} catch (e) {
			say(
				e instanceof AdminApiError && e.code === 'invalid_token'
					? t('dashboard.server.token_invalid')
					: t(errorKey(e)),
				true
			);
		} finally {
			saving = false;
		}
	}

	function saveBranch() {
		const value = branchValue.trim();
		if (value === (settings.branch ?? '')) return;
		void save({ branch: value || null });
	}

	async function copy(kind: 'commands' | 'details', text: string) {
		try {
			await navigator.clipboard.writeText(text);
			copied = kind;
			setTimeout(() => (copied = ''), 2000);
		} catch {
			copied = '';
		}
	}

	function hint(status: UpdateStatus): string {
		const reason = status.reason ?? 'bad_answer';
		if (reason === 'rate_limited') {
			return status.details.rate_reset
				? t('dashboard.server.update_hint.rate_limited', { time: time(status.details.rate_reset) })
				: t('dashboard.server.update_hint.rate_limited_later');
		}
		return t(`dashboard.server.update_hint.${reason}`);
	}
</script>

<div class="mt-4" data-testid="updates">
	<div class="flex flex-wrap items-center gap-2">
		<button
			type="button"
			class="inline-flex items-center gap-1.5 rounded-lg bg-gold px-3 py-1.5 text-sm font-semibold text-black hover:brightness-110 disabled:opacity-50"
			disabled={checking}
			aria-busy={checking}
			onclick={check}
			data-testid="check-updates"
		>
			<Icon name="refresh" class="size-4 {checking ? 'animate-spin motion-reduce:animate-none' : ''}" />{checking
				? t('dashboard.server.checking')
				: t('dashboard.server.check')}
		</button>
		{#if update?.last_success_at}
			<span class="text-xs text-neutral-500" data-testid="last-success">
				{t('dashboard.server.last_success', { time: when(update.last_success_at) })}
			</span>
		{:else if !update}
			<span class="text-xs text-neutral-500">{t('dashboard.server.never_checked')}</span>
		{/if}
	</div>
	{#if message}<p
			class="mt-2 text-xs {messageIsError ? 'text-red-300' : 'text-emerald-300'}"
			role={messageIsError ? 'alert' : 'status'}
		>
			{message}
		</p>{/if}

	{#if update}
		<div
			class="mt-3 rounded-xl border p-3 text-sm {update.state === 'up_to_date'
				? 'border-emerald-400/30 bg-emerald-500/5'
				: update.state === 'update_available'
					? 'border-gold/40 bg-gold/5'
					: 'border-amber-400/40 bg-amber-500/5'}"
			data-testid="update-state"
			data-state={update.state}
			role="status"
		>
			<p
				class="flex items-center gap-2 font-semibold {update.state === 'up_to_date'
					? 'text-emerald-300'
					: update.state === 'update_available'
						? 'text-gold'
						: 'text-amber-300'}"
			>
				<Icon
					name={update.state === 'up_to_date'
						? 'check'
						: update.state === 'update_available'
							? 'download'
							: 'triangle_alert'}
					class="size-4 shrink-0"
				/>
				{t(`dashboard.server.state.${update.state}`)}
			</p>

			{#if update.state === 'up_to_date'}
				<p class="mt-1 text-xs text-neutral-300" data-testid="update-summary">
					{t('dashboard.server.up_to_date_commit', {
						commit:
							update.mode === 'commits'
								? (update.remote?.short ?? build.short_commit ?? '')
								: (update.latest?.tag ?? update.current),
						time: time(update.checked_at)
					})}
				</p>
			{:else if update.state === 'update_available'}
				{#if update.mode === 'commits' && update.behind_by != null}
					<p class="mt-1 text-xs text-neutral-200" data-testid="update-summary">
						{t('dashboard.server.behind', {
							count: update.behind_by,
							branch: branchShown,
							commit: update.remote?.short ?? '',
							date: day(update.remote?.date)
						})}
					</p>
					{#if update.not_on_branch}
						<p class="mt-1 text-xs text-amber-300">
							{t('dashboard.server.not_on_branch_note', { branch: branchShown })}
						</p>
					{/if}
					{#if update.commits.length}
						<p class="mt-2 text-xs font-semibold text-neutral-300">
							{t('dashboard.server.newest_changes')}
						</p>
						<ul class="mt-1 space-y-0.5 text-xs" data-testid="update-commits">
							{#each update.commits as c (c.sha)}
								<li class="flex min-w-0 gap-2">
									<span class="shrink-0 font-mono text-neutral-500">{c.short}</span>
									<span class="min-w-0 truncate text-neutral-200" title={c.title}>{c.title}</span>
								</li>
							{/each}
						</ul>
					{/if}
					{#if update.compare_url}
						<!-- eslint-disable svelte/no-navigation-without-resolve -- GitHub, outside the app -->
						<a
							class="mt-2 inline-flex items-center gap-1 text-xs text-gold underline"
							href={update.compare_url}
							target="_blank"
							rel="noopener noreferrer"
						>
							<Icon name="external" class="size-3.5" />{t('dashboard.server.compare')}
						</a>
					{/if}
				{:else if update.latest}
					<p class="mt-1 text-xs text-neutral-200" data-testid="update-summary">
						{t('dashboard.server.available', { version: update.latest.tag })}
						{#if update.latest.published_at}· {day(update.latest.published_at)}{/if}
					</p>
					{#if update.latest.notes}
						<pre
							class="mt-2 max-h-40 overflow-auto text-xs whitespace-pre-wrap text-neutral-300">{update
								.latest.notes}</pre>
					{/if}
					<!-- eslint-disable svelte/no-navigation-without-resolve -- GitHub's release page, outside the app -->
					<a
						class="mt-2 inline-flex items-center gap-1 text-xs text-gold underline"
						href={update.latest.url}
						target="_blank"
						rel="noopener noreferrer"
					>
						<Icon name="external" class="size-3.5" />{t('dashboard.server.release_page')}
					</a>
				{/if}
				<div class="mt-3">
					<button
						type="button"
						class="inline-flex items-center gap-1 rounded-md border border-white/15 px-2 py-1 text-xs text-neutral-200 hover:border-gold hover:text-gold"
						aria-expanded={showCommands}
						onclick={() => (showCommands = !showCommands)}
						data-testid="how-to-update"
					>
						<Icon name={showCommands ? 'chevron_up' : 'chevron_down'} class="size-3.5" />{t(
							'dashboard.server.how_to_update_button'
						)}
					</button>
					{#if showCommands}
						<p class="mt-2 text-xs text-neutral-300">{t('dashboard.server.how_to_update')}</p>
						<pre
							class="mt-1 overflow-x-auto rounded-lg bg-black/50 p-2 font-mono text-xs text-neutral-100"
							data-testid="update-commands">{commands.join('\n')}</pre>
						<button
							type="button"
							class="mt-2 inline-flex items-center gap-1 text-xs text-neutral-300 hover:text-gold"
							onclick={() => copy('commands', commands.join('\n'))}
						>
							<Icon name={copied === 'commands' ? 'check' : 'copy'} class="size-3.5" />{copied ===
							'commands'
								? t('dashboard.copied')
								: t('dashboard.copy')}
						</button>
						<p class="mt-2 text-xs text-amber-300">{t('dashboard.server.migrations_warning')}</p>
					{/if}
				</div>
			{:else}
				<p class="mt-1 text-xs text-neutral-200" data-testid="update-summary">
					{t(`dashboard.server.update_error.${update.reason ?? 'bad_answer'}`, {
						branch: branchShown
					})}
				</p>
				<p class="mt-1 text-xs text-neutral-400" data-testid="update-hint">{hint(update)}</p>
			{/if}
			{#if update.details.throttled}
				<p class="mt-2 text-xs text-neutral-500">{t('dashboard.server.throttled')}</p>
			{/if}
		</div>

		<details class="mt-2 text-xs" data-testid="update-details">
			<summary class="cursor-pointer text-neutral-400 hover:text-neutral-200">
				{t('dashboard.server.details.title')}
			</summary>
			<dl class="mt-2 grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-neutral-300">
				<dt class="text-neutral-500">{t('dashboard.server.details.mode')}</dt>
				<dd>{t(`dashboard.server.mode.${update.mode}`)}</dd>
				<dt class="text-neutral-500">{t('dashboard.server.details.repo')}</dt>
				<dd class="break-all">{update.details.repo}</dd>
				<dt class="text-neutral-500">{t('dashboard.server.details.local')}</dt>
				<dd class="font-mono break-all">
					{update.details.local_commit ?? t('dashboard.server.commit_unknown')}
				</dd>
				{#if update.details.local_branch}
					<dt class="text-neutral-500">{t('dashboard.server.details.local_branch')}</dt>
					<dd>{update.details.local_branch}</dd>
				{/if}
				{#if update.details.branch}
					<dt class="text-neutral-500">{t('dashboard.server.details.tracked')}</dt>
					<dd>{update.details.branch}</dd>
				{/if}
				{#if update.details.remote_commit}
					<dt class="text-neutral-500">{t('dashboard.server.details.remote')}</dt>
					<dd class="font-mono break-all">{update.details.remote_commit}</dd>
				{/if}
				{#if update.details.comparison}
					<dt class="text-neutral-500">{t('dashboard.server.details.result')}</dt>
					<dd>
						<!-- GitHub's own field names: diagnostics, not prose. -->
						{[
							update.details.comparison,
							update.behind_by != null ? `behind_by=${update.behind_by}` : null,
							update.ahead_by ? `ahead_by=${update.ahead_by}` : null
						]
							.filter(Boolean)
							.join(' · ')}
					</dd>
				{/if}
				{#if update.details.endpoints.length}
					<dt class="text-neutral-500">{t('dashboard.server.details.endpoints')}</dt>
					<dd class="font-mono break-all">
						{#each update.details.endpoints as e (e)}<div>{`GET ${e}`}</div>{/each}
					</dd>
				{/if}
				{#if update.details.http_status}
					<dt class="text-neutral-500">{t('dashboard.server.details.http')}</dt>
					<dd>
						{update.details.http_status}{#if update.details.not_modified}
							· {t('dashboard.server.details.not_modified')}{/if}
					</dd>
				{/if}
				{#if update.details.rate_remaining != null}
					<dt class="text-neutral-500">{t('dashboard.server.details.rate')}</dt>
					<dd>
						{t('dashboard.server.details.rate_value', {
							left: update.details.rate_remaining,
							limit: update.details.rate_limit ?? '?'
						})}
					</dd>
				{/if}
				{#if update.details.rate_reset}
					<dt class="text-neutral-500">{t('dashboard.server.details.reset')}</dt>
					<dd>{when(update.details.rate_reset)}</dd>
				{/if}
				<dt class="text-neutral-500">{t('dashboard.server.details.time')}</dt>
				<dd>{when(update.checked_at)}</dd>
				<dt class="text-neutral-500">{t('dashboard.server.details.duration')}</dt>
				<dd>{t('dashboard.server.details.duration_ms', { n: update.details.duration_ms })}</dd>
				<dt class="text-neutral-500">{t('dashboard.server.details.install')}</dt>
				<dd>
					{t(`dashboard.server.kind.${install.kind}`)} · {t(
						`dashboard.server.certainty.${install.certainty}`
					)}
				</dd>
				<dt class="text-neutral-500">{t('dashboard.server.details.evidence')}</dt>
				<dd>{install.evidence.join(', ') || '—'}</dd>
				<dt class="text-neutral-500">{t('dashboard.server.details.token')}</dt>
				<dd>{update.details.token ? t('dashboard.yes') : t('dashboard.no')}</dd>
			</dl>
			<button
				type="button"
				class="mt-2 inline-flex items-center gap-1 text-xs text-neutral-300 hover:text-gold"
				onclick={() => copy('details', detailsText(update!, build))}
				data-testid="copy-details"
			>
				<Icon name={copied === 'details' ? 'check' : 'copy'} class="size-3.5" />{copied === 'details'
					? t('dashboard.copied')
					: t('dashboard.server.details.copy')}
			</button>
		</details>
	{/if}

	<details class="mt-2 text-xs" data-testid="update-settings">
		<summary class="cursor-pointer text-neutral-400 hover:text-neutral-200">
			{t('dashboard.server.settings')}
		</summary>
		<div class="mt-2 grid gap-2">
			<label class="flex items-center gap-1.5 text-neutral-300">
				<input
					type="checkbox"
					checked={settings.check}
					disabled={saving}
					onchange={(e) => save({ check: (e.currentTarget as HTMLInputElement).checked })}
				/>
				{t('dashboard.server.daily')}
			</label>
			<label class="grid gap-1 text-neutral-400">
				{t('dashboard.server.source')}
				<select
					class="rounded-md border border-white/15 bg-black/30 py-1 pr-8 pl-2 text-neutral-200"
					value={settings.source}
					disabled={saving}
					onchange={(e) => save({ source: (e.currentTarget as HTMLSelectElement).value })}
					data-testid="update-source"
				>
					<option value="auto"
						>{t('dashboard.server.source_auto', {
							mode: t(`dashboard.server.mode.${autoMode}`)
						})}</option
					>
					<option value="commits">{t('dashboard.server.source_commits')}</option>
					<option value="releases">{t('dashboard.server.source_releases')}</option>
				</select>
			</label>
			{#if effectiveMode === 'commits'}
				<label class="grid gap-1 text-neutral-400">
					{t('dashboard.server.tracked_branch')}
					<input
						class="rounded-md border border-white/15 bg-black/30 px-2 py-1 font-mono text-neutral-200"
						value={branchValue}
						placeholder={build.branch || 'main'}
						maxlength="100"
						disabled={saving}
						oninput={(e) => (branchDraft = (e.currentTarget as HTMLInputElement).value)}
						onchange={saveBranch}
						data-testid="update-branch"
					/>
				</label>
			{:else}
				<label class="grid gap-1 text-neutral-400">
					{t('dashboard.server.channel')}
					<select
						class="rounded-md border border-white/15 bg-black/30 py-1 pr-8 pl-2 text-neutral-200"
						value={settings.channel}
						disabled={saving}
						onchange={(e) => save({ channel: (e.currentTarget as HTMLSelectElement).value })}
					>
						<option value="stable">{t('dashboard.server.stable')}</option>
						<option value="beta">{t('dashboard.server.beta')}</option>
					</select>
				</label>
			{/if}
			<div class="grid gap-1 text-neutral-400">
				<span>{t('dashboard.server.token')}</span>
				<p class="text-neutral-500" data-testid="token-state">
					{settings.has_token ? t('dashboard.server.token_saved') : t('dashboard.server.token_none')}
				</p>
				<div class="flex flex-wrap gap-2">
					<input
						type="password"
						autocomplete="off"
						class="min-w-0 flex-1 rounded-md border border-white/15 bg-black/30 px-2 py-1 font-mono text-neutral-200"
						placeholder={t('dashboard.server.token_placeholder')}
						aria-label={t('dashboard.server.token')}
						bind:value={newToken}
						disabled={saving}
						data-testid="token-input"
					/>
					<button
						type="button"
						class="rounded-md border border-white/15 px-2 py-1 text-neutral-200 hover:border-gold hover:text-gold disabled:opacity-50"
						disabled={saving || !newToken.trim()}
						onclick={() => save({ token: newToken.trim() })}>{t('dashboard.server.token_save')}</button
					>
					{#if settings.has_token}
						<button
							type="button"
							class="rounded-md border border-white/15 px-2 py-1 text-neutral-200 hover:border-red-400 hover:text-red-300 disabled:opacity-50"
							disabled={saving}
							onclick={() => save({ token: '' })}>{t('dashboard.server.token_remove')}</button
						>
					{/if}
				</div>
			</div>
		</div>
	</details>
</div>
