<!--
  Faza 43 — "Serwer": name, version, build, uptime, system, FFmpeg,
  PostgreSQL, time zone; how LisekMovie is installed (and how sure the
  server is); updates.

  - "Sprawdź aktualizacje" asks GitHub through the server.
  - The daily check can be turned off, and the channel set (stable or beta).
  - An update is never started from here: the tile shows the commands for
    this type of installation, ready to copy (docs/AKTUALIZACJE.md).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { formatDuration } from '$lib/stats/format';
	import Icon from '$lib/components/Icon.svelte';
	import Tile from './Tile.svelte';
	import type { Poll } from './poll.svelte';
	import {
		checkUpdates,
		errorKey,
		saveUpdateSettings,
		type ServerInfo,
		type UpdateStatus
	} from './api';
	import { updateCommands } from './updates';

	let {
		poll,
		token,
		collapsed,
		ontoggle
	}: { poll: Poll<ServerInfo>; token: string; collapsed: boolean; ontoggle: (id: string) => void } =
		$props();

	let checking = $state(false);
	let checkError = $state('');
	let fresh = $state<UpdateStatus | null>(null);
	let copied = $state(false);

	const info = $derived(poll.data);
	const update = $derived(fresh ?? info?.update ?? null);
	const install = $derived(info?.installation);
	const commands = $derived(install ? updateCommands(install, update?.latest?.tag ?? null) : []);

	async function check() {
		checking = true;
		checkError = '';
		try {
			fresh = await checkUpdates(token);
		} catch (e) {
			checkError = t(errorKey(e));
		} finally {
			checking = false;
		}
	}

	async function setUpdates(patch: Partial<{ check: boolean; channel: string }>) {
		if (!info) return;
		try {
			const saved = await saveUpdateSettings(token, { ...info.update_settings, ...patch });
			info.update_settings = saved;
		} catch (e) {
			checkError = t(errorKey(e));
		}
	}

	async function copy() {
		try {
			await navigator.clipboard.writeText(commands.join('\n'));
			copied = true;
		} catch {
			copied = false;
		}
	}
</script>

<Tile
	id="server"
	title={t('dashboard.server.title')}
	icon="server"
	loading={poll.loading && !info}
	error={poll.error}
	onretry={() => poll.retry()}
	{collapsed}
	{ontoggle}
	badge={update?.update_available ? t('dashboard.server.update_badge') : null}
>
	{#if info && install}
		<dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm" data-testid="server-facts">
			{#if info.name}<dt class="text-neutral-400">{t('dashboard.server.name')}</dt>
				<dd>{info.name}</dd>{/if}
			<dt class="text-neutral-400">{t('dashboard.server.version')}</dt>
			<dd>
				<span class="font-semibold text-white" data-testid="server-version">{info.version}</span>
				{#if info.commit}<span class="ml-1 font-mono text-xs text-neutral-400"
						>{info.commit.slice(0, 10)}</span
					>{/if}
				{#if info.build_date}<span class="ml-1 text-xs text-neutral-500"
						>({new Date(info.build_date).toLocaleDateString()})</span
					>{/if}
			</dd>
			<dt class="text-neutral-400">{t('dashboard.server.api')}</dt>
			<dd>{t('dashboard.server.api_version', { n: info.api_version })}</dd>
			<dt class="text-neutral-400">{t('dashboard.server.uptime')}</dt>
			<dd>{formatDuration(info.uptime_seconds)}</dd>
			<dt class="text-neutral-400">{t('dashboard.server.system')}</dt>
			<dd>{info.os} · {info.arch}</dd>
			<dt class="text-neutral-400">{t('dashboard.server.ffmpeg')}</dt>
			<dd>{info.ffmpeg ?? '—'}</dd>
			<dt class="text-neutral-400">{t('dashboard.server.postgres')}</dt>
			<dd>{info.postgres ?? '—'}</dd>
			<dt class="text-neutral-400">{t('dashboard.server.timezone')}</dt>
			<dd>{info.timezone}</dd>
			<dt class="text-neutral-400">{t('dashboard.server.address')}</dt>
			<dd class="font-mono text-xs">{info.bind_address}</dd>
		</dl>

		<div class="mt-4 rounded-xl bg-black/20 p-3" data-testid="install">
			<p class="flex items-center gap-2 text-sm">
				<Icon
					name={install.kind === 'docker'
						? 'stack'
						: install.kind === 'source'
							? 'code'
							: 'download'}
					class="size-4 text-gold"
				/>
				<span class="font-semibold">{t(`dashboard.server.kind.${install.kind}`)}</span>
				<span
					class="ml-auto rounded-full px-2 py-0.5 text-xs {install.certainty === 'high'
						? 'bg-emerald-500/15 text-emerald-300'
						: install.certainty === 'medium'
							? 'bg-amber-500/15 text-amber-300'
							: 'bg-white/10 text-neutral-300'}"
				>
					{t(`dashboard.server.certainty.${install.certainty}`)}
				</span>
			</p>
			<p class="mt-1 text-xs text-neutral-400">{t(`dashboard.server.kind_help.${install.kind}`)}</p>
			{#if install.in_container}
				<p class="mt-1 text-xs text-neutral-400">
					{t('dashboard.server.container_devices', {
						dri: install.dev_dri ? t('dashboard.yes') : t('dashboard.no'),
						nvidia: install.dev_nvidia ? t('dashboard.yes') : t('dashboard.no')
					})}
				</p>
			{/if}
			<p class="mt-1 truncate text-xs text-neutral-500" title={install.evidence.join(', ')}>
				{t('dashboard.server.evidence', { list: install.evidence.join(', ') || '—' })}
			</p>
		</div>

		<div class="mt-4" data-testid="updates">
			<div class="flex flex-wrap items-center gap-2">
				<button
					type="button"
					class="inline-flex items-center gap-1.5 rounded-lg bg-gold px-3 py-1.5 text-sm font-semibold text-black hover:brightness-110 disabled:opacity-50"
					disabled={checking}
					onclick={check}
					data-testid="check-updates"
				>
					<Icon name="refresh" class="size-4" />{checking
						? t('dashboard.server.checking')
						: t('dashboard.server.check')}
				</button>
				<label class="flex items-center gap-1.5 text-xs text-neutral-300">
					<input
						type="checkbox"
						checked={info.update_settings.check}
						onchange={(e) => setUpdates({ check: (e.currentTarget as HTMLInputElement).checked })}
					/>
					{t('dashboard.server.daily')}
				</label>
				<select
					class="rounded-md border border-white/15 bg-black/30 px-2 py-1 text-xs text-neutral-200"
					value={info.update_settings.channel}
					onchange={(e) => setUpdates({ channel: (e.currentTarget as HTMLSelectElement).value })}
					aria-label={t('dashboard.server.channel')}
				>
					<option value="stable">{t('dashboard.server.stable')}</option>
					<option value="beta">{t('dashboard.server.beta')}</option>
				</select>
			</div>
			{#if checkError}<p class="mt-2 text-xs text-red-300" role="alert">{checkError}</p>{/if}
			{#if update}
				{#if update.error}
					<p class="mt-2 text-xs text-amber-300">
						{t(`dashboard.server.update_error.${update.error}`)}
					</p>
				{/if}
				{#if update.update_available && update.latest}
					<div class="mt-3 rounded-xl border border-gold/40 bg-gold/5 p-3 text-sm">
						<p class="font-semibold text-gold">
							{t('dashboard.server.available', { version: update.latest.tag })}
						</p>
						{#if update.latest.published_at}<p class="text-xs text-neutral-400">
								{new Date(update.latest.published_at).toLocaleDateString()}
							</p>{/if}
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
						<p class="mt-3 text-xs text-neutral-300">{t('dashboard.server.how_to_update')}</p>
						<pre
							class="mt-1 overflow-x-auto rounded-lg bg-black/50 p-2 font-mono text-xs text-neutral-100"
							data-testid="update-commands">{commands.join('\n')}</pre>
						<button
							type="button"
							class="mt-2 inline-flex items-center gap-1 text-xs text-neutral-300 hover:text-gold"
							onclick={copy}
						>
							<Icon name={copied ? 'check' : 'copy'} class="size-3.5" />{copied
								? t('dashboard.copied')
								: t('dashboard.copy')}
						</button>
						<p class="mt-2 text-xs text-amber-300">{t('dashboard.server.migrations_warning')}</p>
					</div>
				{:else if update.checked_at && !update.error}
					<p class="mt-2 flex items-center gap-1.5 text-xs text-emerald-300">
						<Icon name="check" class="size-4" />{t('dashboard.server.up_to_date')}
					</p>
				{/if}
				{#if update.checked_at}
					<p class="mt-1 text-xs text-neutral-500">
						{t('dashboard.server.checked_at', {
							time: new Date(update.checked_at).toLocaleString()
						})}
					</p>
				{/if}
			{/if}
		</div>
	{/if}
</Tile>
