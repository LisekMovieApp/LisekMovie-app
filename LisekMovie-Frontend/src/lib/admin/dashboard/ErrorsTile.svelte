<!--
  Faza 43 — "Ostatnie błędy i ostrzeżenia": the server's warnings and
  errors (grouped, with a count), the alerts from the database (failed
  sign-ins, locked accounts, failed scans, TV channels with nothing to
  show) and library folders that do not answer.

  - Known messages are explained in plain words.
  - Harmless ones ("Informacje") stay hidden unless asked for.
  - "Szczegóły" shows the full entry (request id, path); "Kopiuj" puts it
    on the clipboard; "Ukryj" hides one group.
  - "Oznacz jako przeczytane" clears the tab's badge.
  - Faza 47: browser tabs left on an older version after an update are
    information ("Nieaktualna karta przeglądarki"), listed apart with how
    many times and accounts; never an error, never in the badge.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { resolve } from '$app/paths';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import Tile from './Tile.svelte';
	import type { Poll } from './poll.svelte';
	import type { ErrorGroup, ErrorsResponse, PanelSettings } from './api';
	import { errorDetails, errorExplanation, visibleErrors } from './format';

	let {
		poll,
		settings,
		onsettings,
		collapsed,
		ontoggle
	}: {
		poll: Poll<ErrorsResponse>;
		settings: PanelSettings;
		onsettings: (patch: PanelSettings) => void;
		collapsed: boolean;
		ontoggle: (id: string) => void;
	} = $props();

	let level = $state<'all' | 'error' | 'warn'>('all');
	let source = $state('all');
	let open = $state<ErrorGroup | null>(null);
	let copied = $state('');

	const data = $derived(poll.data);
	const infos = $derived(
		(data?.groups ?? []).filter((g) => g.level === 'info' && !(settings.hidden_errors ?? []).includes(g.key))
	);
	const groups = $derived(
		visibleErrors((data?.groups ?? []).filter((g) => g.level !== 'info'), {
			hidden: settings.hidden_errors ?? [],
			showNoise: settings.show_noise ?? false,
			level,
			source
		})
	);
	const sources = $derived([...new Set((data?.groups ?? []).map((g) => g.source))].sort());
	const noise = $derived((data?.groups ?? []).filter((g) => g.noise).length);

	async function copy(group: ErrorGroup) {
		try {
			await navigator.clipboard.writeText(errorDetails(group));
			copied = group.key;
		} catch {
			copied = '';
		}
	}

	function hide(group: ErrorGroup) {
		onsettings({ hidden_errors: [...(settings.hidden_errors ?? []), group.key].slice(-500) });
	}
</script>

<Tile
	id="errors"
	title={t('dashboard.errors.title')}
	icon="alert"
	loading={poll.loading && !data}
	error={poll.error}
	onretry={() => poll.retry()}
	{collapsed}
	{ontoggle}
	badge={data ? t('dashboard.errors.badge', { n: data.summary.errors_24h }) : null}
>
	{#snippet actions()}
		<button
			type="button"
			class="rounded-lg border border-white/15 px-2.5 py-1.5 text-xs text-neutral-200 hover:border-gold hover:text-gold"
			onclick={() => onsettings({ errors_seen_at: new Date().toISOString() })}
			data-testid="errors-read"
		>
			{t('dashboard.errors.mark_read')}
		</button>
	{/snippet}
	{#if data}
		<ul class="mb-3 space-y-1.5 text-sm" data-testid="alerts">
			{#if data.alerts.failed_logins_24h > 0}
				<li class="flex items-center gap-2 text-amber-300">
					<Icon name="shield" class="size-4" />{t('dashboard.errors.failed_logins', {
						n: data.alerts.failed_logins_24h
					})}
					<a
						class="ml-auto text-xs text-neutral-400 underline hover:text-gold"
						href={resolve('/admin/clients')}>{t('dashboard.errors.see')}</a
					>
				</li>
			{/if}
			{#if data.alerts.locked_keys > 0}
				<li class="flex items-center gap-2 text-amber-300">
					<Icon name="lock" class="size-4" />{t('dashboard.errors.locked', {
						n: data.alerts.locked_keys
					})}
				</li>
			{/if}
			{#if data.alerts.failed_scans_24h > 0}
				<li class="flex items-center gap-2 text-red-300">
					<Icon name="refresh" class="size-4" />{t('dashboard.errors.failed_scans', {
						n: data.alerts.failed_scans_24h
					})}
				</li>
			{/if}
			<!-- Faza 51: duplicates, unrecognised titles ... in Ostrzeżenia. -->
			{#if (data.alerts.library_problems ?? 0) > 0}
				<li class="flex items-center gap-2 text-amber-300" data-testid="library-problems">
					<Icon name="library" class="size-4" />{t('dashboard.errors.library_problems', {
						n: data.alerts.library_problems ?? 0
					})}
					<a
						class="ml-auto text-xs text-neutral-400 underline hover:text-gold"
						href={resolve('/admin/media/fallback')}>{t('dashboard.errors.see')}</a
					>
				</li>
			{/if}
			{#each data.alerts.empty_channels as c (c.id)}
				<li class="flex items-center gap-2 text-amber-300">
					<Icon name="tv" class="size-4" />{t('dashboard.errors.empty_channel', { name: c.name })}
					<a
						class="ml-auto text-xs text-neutral-400 underline hover:text-gold"
						href={resolve(`/admin/tv/channels/${c.id}`)}>{t('dashboard.errors.studio')}</a
					>
				</li>
			{/each}
			<!-- Faza 52: a target that rests after a series of failures. -->
			{#each data.paused_targets ?? [] as target (target.name)}
				<li class="flex items-center gap-2 text-red-300" data-testid="paused-target">
					<Icon name="bell_off" class="size-4" />{t('dashboard.errors.paused_target', { name: target.name })}
					<a class="ml-auto text-xs text-neutral-400 underline hover:text-gold" href={resolve('/admin/notifications')}>{t('dashboard.errors.see')}</a>
				</li>
			{/each}
			{#each data.unreachable_folders as path (path)}
				<li class="flex items-center gap-2 text-red-300">
					<Icon name="drive" class="size-4" /><span class="truncate"
						>{t('dashboard.errors.folder', { path })}</span
					>
				</li>
			{/each}
		</ul>
		<div class="mb-3 flex flex-wrap items-center gap-2 text-xs">
			<select
				class="rounded-md border border-white/15 bg-black/30 py-1 pr-8 pl-2 text-neutral-200"
				bind:value={level}
				aria-label={t('dashboard.errors.level')}
			>
				<option value="all">{t('dashboard.errors.all_levels')}</option>
				<option value="error">{t('dashboard.errors.only_errors')}</option>
				<option value="warn">{t('dashboard.errors.only_warnings')}</option>
			</select>
			<select
				class="rounded-md border border-white/15 bg-black/30 py-1 pr-8 pl-2 text-neutral-200"
				bind:value={source}
				aria-label={t('dashboard.errors.source')}
			>
				<option value="all">{t('dashboard.errors.all_sources')}</option>
				{#each sources as s (s)}<option value={s}>{t(`dashboard.errors.sources.${s}`)}</option
					>{/each}
			</select>
			{#if noise > 0}
				<label class="flex items-center gap-1.5 text-neutral-400">
					<input
						type="checkbox"
						checked={settings.show_noise ?? false}
						onchange={(e) =>
							onsettings({ show_noise: (e.currentTarget as HTMLInputElement).checked })}
					/>
					{t('dashboard.errors.show_noise', { n: noise })}
				</label>
			{/if}
			<a class="ml-auto text-neutral-400 underline hover:text-gold" href={resolve('/admin/logs')}
				>{t('dashboard.errors.all_logs')}</a
			>
		</div>
		{#if groups.length === 0}
			<p class="py-3 text-sm text-neutral-400">{t('dashboard.errors.none')}</p>
		{:else}
			<ul class="max-h-96 divide-y divide-white/5 overflow-y-auto pr-1" data-testid="error-groups">
				{#each groups as g (g.key)}
					{@const explained = errorExplanation(g)}
					<li class="flex items-start gap-2 py-2 text-sm">
						<Icon
							name={g.level === 'error' ? 'alert' : 'info'}
							class="mt-0.5 size-4 shrink-0 {g.level === 'error'
								? 'text-red-400'
								: 'text-amber-300'}"
						/>
						<div class="min-w-0 flex-1">
							<p class="text-neutral-100">{explained ? t(explained) : g.message}</p>
							<p class="truncate text-xs text-neutral-500">
								{t(`dashboard.errors.sources.${g.source}`)} · {new Date(g.last_at).toLocaleString()}
								{#if g.count > 1}· {t('dashboard.errors.times', { count: g.count })}{/if}
							</p>
						</div>
						<div class="flex shrink-0 gap-1">
							<button
								type="button"
								class="rounded p-1 text-neutral-400 hover:text-gold"
								aria-label={t('dashboard.errors.details')}
								title={t('dashboard.errors.details')}
								onclick={() => (open = g)}
							>
								<Icon name="info" class="size-4" />
							</button>
							<button
								type="button"
								class="rounded p-1 text-neutral-400 hover:text-gold"
								aria-label={t('dashboard.errors.copy')}
								title={copied === g.key ? t('dashboard.errors.copied') : t('dashboard.errors.copy')}
								onclick={() => copy(g)}
							>
								<Icon name={copied === g.key ? 'check' : 'copy'} class="size-4" />
							</button>
							<button
								type="button"
								class="rounded p-1 text-neutral-400 hover:text-gold"
								aria-label={t('dashboard.errors.hide')}
								title={t('dashboard.errors.hide')}
								onclick={() => hide(g)}
							>
								<Icon name="close" class="size-4" />
							</button>
						</div>
					</li>
				{/each}
			</ul>
		{/if}
		{#if infos.length > 0}
			<section class="mt-3 border-t border-white/10 pt-3" data-testid="error-infos">
				<h3 class="mb-1.5 text-xs font-semibold tracking-wide text-neutral-400 uppercase">
					{t('dashboard.errors.infos')}
				</h3>
				<ul class="space-y-1.5">
					{#each infos as g (g.key)}
						{@const explained = errorExplanation(g)}
						<li class="flex items-start gap-2 text-sm" data-code={g.code}>
							<Icon name="info" class="mt-0.5 size-4 shrink-0 text-sky-300" />
							<div class="min-w-0 flex-1">
								<p class="text-neutral-200">{explained ? t(explained) : g.message}</p>
								{#if g.code}<p class="text-xs text-neutral-400">{t(`dashboard.errors.code_help.${g.code}`)}</p>{/if}
								<p class="truncate text-xs text-neutral-500">
									{new Date(g.last_at).toLocaleString()} · {t('dashboard.errors.times', { count: g.count })}{#if g.users.length}<span>&nbsp;· </span>{t('dashboard.errors.accounts', { count: g.users.length })}{/if}
								</p>
							</div>
							<button
								type="button"
								class="shrink-0 rounded p-1 text-neutral-400 hover:text-gold"
								aria-label={t('dashboard.errors.details')}
								title={t('dashboard.errors.details')}
								onclick={() => (open = g)}
							>
								<Icon name="info" class="size-4" />
							</button>
						</li>
					{/each}
				</ul>
			</section>
		{/if}
	{/if}
</Tile>

{#if open}
	{@const g = open}
	<Modal title={t('dashboard.errors.details')} size="lg" onclose={() => (open = null)}>
		<dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
			<dt class="text-neutral-400">{t('dashboard.errors.level')}</dt>
			<dd>{g.level}</dd>
			<dt class="text-neutral-400">{t('dashboard.errors.source')}</dt>
			<dd>{g.source} · {g.target}</dd>
			<dt class="text-neutral-400">{t('dashboard.errors.count')}</dt>
			<dd>{g.count}</dd>
			<dt class="text-neutral-400">{t('dashboard.errors.first')}</dt>
			<dd>{new Date(g.first_at).toLocaleString()}</dd>
			<dt class="text-neutral-400">{t('dashboard.errors.last')}</dt>
			<dd>{new Date(g.last_at).toLocaleString()}</dd>
			{#each Object.entries(g.fields ?? {}) as [k, v] (k)}
				<dt class="text-neutral-400">{k}</dt>
				<dd class="break-all">{String(v)}</dd>
			{/each}
		</dl>
		<pre
			class="mt-3 max-h-64 overflow-auto rounded-lg bg-black/40 p-3 text-xs whitespace-pre-wrap text-neutral-200">{g.message}</pre>
		{#snippet footer()}
			<div class="flex justify-end gap-2">
				<button
					type="button"
					class="rounded-lg border border-white/15 px-4 py-2 text-neutral-200 hover:border-gold"
					onclick={() => copy(g)}>{t('dashboard.errors.copy')}</button
				>
				<button
					type="button"
					class="rounded-lg bg-gold px-4 py-2 font-semibold text-black"
					onclick={() => (open = null)}>{t('dashboard.close')}</button
				>
			</div>
		{/snippet}
	</Modal>
{/if}
