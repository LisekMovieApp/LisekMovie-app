<!--
  Faza 43 — "Ostatnia aktywność": sign-ins (and failed ones), new devices,
  finished scans, new items, and what administrators did (remote
  commands, messages, update checks, restarts: the audit log).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon, { type IconName } from '$lib/components/Icon.svelte';
	import Avatar from '$lib/components/Avatar.svelte';
	import { avatarUrl } from '$lib/stats/api';
	import Tile from './Tile.svelte';
	import type { Poll } from './poll.svelte';
	import type { ActivityRow } from './api';

	let {
		poll,
		token,
		collapsed,
		ontoggle
	}: {
		poll: Poll<ActivityRow[]>;
		token: string;
		collapsed: boolean;
		ontoggle: (id: string) => void;
	} = $props();

	const icons: Record<string, IconName> = {
		login: 'user',
		login_failed: 'shield',
		device: 'smartphone',
		scan: 'refresh',
		admin: 'settings',
		added: 'plus'
	};

	function line(row: ActivityRow): string {
		const name = row.name ?? '?';
		switch (row.kind) {
			case 'login':
				return t('dashboard.activity.login', { name, app: row.extra ?? '' });
			case 'login_failed':
				return t('dashboard.activity.login_failed', { name });
			case 'device':
				return t('dashboard.activity.device', { name, app: row.detail ?? '' });
			case 'scan':
				return t('dashboard.activity.scan', {
					name,
					status: t(`dashboard.storage.scan_status.${row.detail ?? 'unknown'}`),
					files: row.extra ?? '0'
				});
			case 'added':
				return t('dashboard.activity.added', { n: row.detail ?? '0' });
			case 'admin':
				return t('dashboard.activity.admin', {
					name,
					action: t(`dashboard.activity.action.${row.detail ?? 'other'}`),
					extra: row.extra ?? ''
				});
			default:
				return name;
		}
	}
</script>

<Tile
	id="activity"
	title={t('dashboard.activity.title')}
	icon="activity"
	loading={poll.loading && !poll.data}
	error={poll.error}
	onretry={() => poll.retry()}
	{collapsed}
	{ontoggle}
>
	{#if poll.data}
		{#if poll.data.length === 0}
			<p class="text-sm text-neutral-400">{t('dashboard.activity.none')}</p>
		{:else}
			<ul class="max-h-96 space-y-2 overflow-y-auto pr-1" data-testid="activity">
				{#each poll.data as row, i (row.kind + row.at + i)}
					<li class="flex items-center gap-2 text-sm">
						{#if row.user_id && row.name}
							<Avatar
								username={row.name}
								url={avatarUrl(row.user_id, row.avatar_version, token)}
								class="size-7 text-xs"
							/>
						{:else}
							<span class="grid size-7 shrink-0 place-items-center rounded-full bg-white/5"
								><Icon name={icons[row.kind] ?? 'info'} class="size-4 text-neutral-400" /></span
							>
						{/if}
						<span
							class="min-w-0 flex-1 truncate {row.kind === 'login_failed'
								? 'text-amber-300'
								: 'text-neutral-200'}">{line(row)}</span
						>
						<time class="shrink-0 text-xs text-neutral-500" datetime={row.at}
							>{new Date(row.at).toLocaleTimeString([], {
								hour: '2-digit',
								minute: '2-digit'
							})}</time
						>
					</li>
				{/each}
			</ul>
		{/if}
	{/if}
</Tile>
