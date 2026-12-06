<!--
  Faza 35 — Users: the activity ranking (avatar, time, sessions, plays,
  active days, last activity, change against the previous period). A
  click opens the account's card; two ticked accounts are compared side
  by side.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Avatar from '$lib/components/Avatar.svelte';
	import StatsCard from '../StatsCard.svelte';
	import { Loader } from '../loader.svelte';
	import { avatarUrl, statsGet, type UserActivity, type UsersResponse } from '../api';
	import { change, formatChange, formatDateTime, formatDuration, formatNumber } from '../format';
	import { toggle } from '../query';

	let {
		token,
		query,
		compare,
		onuser
	}: { token: string; query: string; compare: boolean; onuser: (id: string) => void } = $props();

	const data = new Loader<UsersResponse>((qs) => statsGet(token, 'users', qs));
	$effect(() => {
		if (token) void data.load(query);
	});
	let picked = $state<string[]>([]);

	const d = $derived(data.data);
	const before = $derived(new Map((d?.previous ?? []).map((u) => [u.user_id, u.seconds])));
	const pair = $derived(
		picked.map((id) => d?.users.find((u) => u.user_id === id)).filter((u): u is UserActivity => !!u)
	);
	const metrics: { key: keyof UserActivity; label: string; format: (v: number) => string }[] = [
		{ key: 'seconds', label: 'analytics.kpi.time', format: formatDuration },
		{ key: 'sessions', label: 'analytics.kpi.sessions', format: (v) => formatNumber(v) },
		{ key: 'plays', label: 'analytics.kpi.plays', format: (v) => formatNumber(v) },
		{ key: 'completed', label: 'analytics.col.completed', format: (v) => formatNumber(v) },
		{ key: 'active_days', label: 'analytics.col.active_days', format: (v) => formatNumber(v) }
	];
</script>

<div class="flex flex-col gap-5">
	{#if pair.length === 2}
		<StatsCard title={t('analytics.compare_users')}>
			{#snippet actions()}
				<button
					type="button"
					class="rounded px-2 py-1 text-xs text-neutral-400 hover:text-gold"
					onclick={() => (picked = [])}>{t('analytics.clear_compare')}</button
				>
			{/snippet}
			<div class="grid grid-cols-[1fr_auto_1fr] items-center gap-x-4 gap-y-3 text-sm">
				{#each pair as u, i (u.user_id)}
					<div
						class="flex items-center gap-2 {i === 0 ? 'justify-end' : 'col-start-3'}"
						style:grid-row="1"
					>
						<Avatar
							username={u.username}
							url={avatarUrl(u.user_id, u.avatar_version, token)}
							class="size-8 text-sm"
						/>
						<span class="font-medium">{u.username}</span>
					</div>
				{/each}
				{#each metrics as m (m.key)}
					{@const a = Number(pair[0][m.key]) || 0}
					{@const b = Number(pair[1][m.key]) || 0}
					{@const max = Math.max(a, b, 1)}
					<div class="flex items-center justify-end gap-2">
						<span class="tabular-nums">{m.format(a)}</span>
						<span class="h-2 rounded-full bg-gold" style:width={`${(a / max) * 8}rem`}></span>
					</div>
					<span class="text-center text-xs text-neutral-400">{t(m.label)}</span>
					<div class="flex items-center gap-2">
						<span class="h-2 rounded-full bg-[#4fb3a9]" style:width={`${(b / max) * 8}rem`}></span>
						<span class="tabular-nums">{m.format(b)}</span>
					</div>
				{/each}
			</div>
		</StatsCard>
	{/if}

	<StatsCard
		title={t('analytics.user_ranking')}
		subtitle={t('analytics.user_ranking_hint')}
		loading={data.loading && !d}
		error={data.error}
		onretry={data.retry}
		empty={d?.users.length === 0}
		emptyText={t('analytics.empty_period')}
		skeleton="list"
	>
		<div class="overflow-x-auto">
			<table class="w-full min-w-[44rem] text-left text-sm">
				<thead class="text-xs text-neutral-400">
					<tr>
						<th class="w-8 py-2 font-normal"
							><span class="sr-only">{t('analytics.compare_pick')}</span></th
						>
						<th class="py-2 pr-3 font-normal">{t('analytics.col.user')}</th>
						<th class="py-2 pr-3 text-right font-normal">{t('analytics.col.time')}</th>
						{#if compare}<th class="py-2 pr-3 text-right font-normal"
								>{t('analytics.col.change')}</th
							>{/if}
						<th class="py-2 pr-3 text-right font-normal">{t('analytics.kpi.sessions')}</th>
						<th class="py-2 pr-3 text-right font-normal">{t('analytics.kpi.plays')}</th>
						<th class="py-2 pr-3 text-right font-normal">{t('analytics.col.active_days')}</th>
						<th class="py-2 font-normal">{t('analytics.col.last_active')}</th>
					</tr>
				</thead>
				<tbody>
					{#each d?.users ?? [] as u, i (u.user_id)}
						{@const delta = change(u.seconds, before.get(u.user_id) ?? 0)}
						<tr class="border-t border-white/5">
							<td class="py-2">
								<input
									type="checkbox"
									class="accent-gold"
									aria-label={t('analytics.compare_with', { name: u.username })}
									checked={picked.includes(u.user_id)}
									disabled={!picked.includes(u.user_id) && picked.length >= 2}
									onchange={() => (picked = toggle(picked, u.user_id))}
								/>
							</td>
							<td class="py-2 pr-3">
								<button
									type="button"
									class="flex items-center gap-2.5 text-left hover:text-gold focus-visible:outline-2 focus-visible:outline-gold"
									onclick={() => onuser(u.user_id)}
								>
									<span class="w-5 text-right text-xs text-neutral-500 tabular-nums">{i + 1}</span>
									<Avatar
										username={u.username}
										url={avatarUrl(u.user_id, u.avatar_version, token)}
										class="size-8 text-sm"
									/>
									<span class="truncate font-medium">{u.username}</span>
								</button>
							</td>
							<td class="py-2 pr-3 text-right tabular-nums">{formatDuration(u.seconds)}</td>
							{#if compare}
								<td
									class="py-2 pr-3 text-right text-xs tabular-nums {delta === null
										? 'text-neutral-500'
										: delta >= 0
											? 'text-emerald-300'
											: 'text-red-300'}"
									>{delta === null ? t('analytics.new') : formatChange(delta)}</td
								>
							{/if}
							<td class="py-2 pr-3 text-right tabular-nums">{formatNumber(u.sessions)}</td>
							<td class="py-2 pr-3 text-right tabular-nums">{formatNumber(u.plays)}</td>
							<td class="py-2 pr-3 text-right tabular-nums">{formatNumber(u.active_days)}</td>
							<td class="py-2 whitespace-nowrap text-neutral-400"
								>{formatDateTime(u.last_active)}</td
							>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	</StatsCard>
</div>
