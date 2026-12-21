<!--
  Faza 43 — "Serwer": name, version, build, uptime, system, FFmpeg,
  PostgreSQL, time zone; how LisekMovie is installed (and how sure the
  server is); updates.

  - Faza 45: the build's commit (link to GitHub), branch, date, "modified
    locally"; a warning when the build does not know its commit.
  - Updates: `UpdatesPanel` (three states, details, settings).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { formatDuration } from '$lib/stats/format';
	import Icon from '$lib/components/Icon.svelte';
	import Tile from './Tile.svelte';
	import UpdatesPanel from './UpdatesPanel.svelte';
	import type { Poll } from './poll.svelte';
	import type { ServerInfo, UpdateStatus } from './api';

	let {
		poll,
		token,
		collapsed,
		ontoggle
	}: { poll: Poll<ServerInfo>; token: string; collapsed: boolean; ontoggle: (id: string) => void } =
		$props();

	let fresh = $state<UpdateStatus | null>(null);

	const info = $derived(poll.data);
	const update = $derived(fresh ?? info?.update ?? null);
	const install = $derived(info?.installation);
	const build = $derived(info?.build);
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
	badge={update?.state === 'update_available' ? t('dashboard.server.update_badge') : null}
>
	{#if info && install}
		<dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm" data-testid="server-facts">
			{#if info.name}<dt class="text-neutral-400">{t('dashboard.server.name')}</dt>
				<dd>{info.name}</dd>{/if}
			<dt class="text-neutral-400">{t('dashboard.server.version')}</dt>
			<dd>
				<span class="font-semibold text-white" data-testid="server-version">{info.version}</span>
			</dd>
			{#if build}
				<!-- Faza 45: what this binary was built from. -->
				<dt class="text-neutral-400">{t('dashboard.server.commit')}</dt>
				<dd class="flex flex-wrap items-center gap-x-2 gap-y-1" data-testid="server-commit">
					{#if build.short_commit && build.commit_url}
						<!-- eslint-disable svelte/no-navigation-without-resolve -- GitHub, outside the app -->
						<a
							class="font-mono text-xs text-gold underline"
							href={build.commit_url}
							target="_blank"
							rel="noopener noreferrer"
							title={build.commit}>{build.short_commit}</a
						>
					{:else}
						<span class="text-xs text-amber-300">{t('dashboard.server.commit_unknown')}</span>
					{/if}
					{#if build.dirty}
						<span
							class="rounded-full bg-amber-500/15 px-2 py-0.5 text-xs text-amber-300"
							title={t('dashboard.server.dirty_help')}
							data-testid="build-dirty">{t('dashboard.server.dirty')}</span
						>
					{/if}
				</dd>
				{#if build.branch}
					<dt class="text-neutral-400">{t('dashboard.server.branch')}</dt>
					<dd class="font-mono text-xs">{build.branch}</dd>
				{/if}
				{#if build.date}
					<dt class="text-neutral-400">{t('dashboard.server.build_date')}</dt>
					<dd>{new Date(build.date).toLocaleString()}</dd>
				{/if}
			{/if}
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

		{#if build && !build.commit}
			<p
				class="mt-3 flex items-start gap-2 rounded-lg bg-amber-500/10 p-2 text-xs text-amber-200"
				role="note"
				data-testid="commit-unknown"
			>
				<Icon name="triangle_alert" class="mt-0.5 size-4 shrink-0" />{t(
					'dashboard.server.commit_unknown_warning'
				)}
			</p>
		{/if}

		<UpdatesPanel {info} {token} {update} onstatus={(s) => (fresh = s)} />
	{/if}
</Tile>
