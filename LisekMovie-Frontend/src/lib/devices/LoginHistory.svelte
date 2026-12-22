<!--
  Faza 37 — rows of the sign-in log: when, account (optional), result with
  the reason of a failure, app and version, device, method and place.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { formatDateTime } from '$lib/stats/format';
	import type { LoginEntry } from './api';
	import { appIcon, clientName, loginMethod, loginReason, placeLabel } from './labels';

	let { logins, showUser = false }: { logins: LoginEntry[]; showUser?: boolean } = $props();
</script>

{#if logins.length === 0}
	<p class="text-sm text-neutral-400">{t('devices.logins_empty')}</p>
{:else}
	<div class="overflow-x-auto">
		<table class="w-full text-left text-sm whitespace-nowrap">
			<thead class="text-xs text-neutral-400">
				<tr>
					<th class="py-2 pr-3 font-normal">{t('devices.col_when')}</th>
					{#if showUser}<th class="py-2 pr-3 font-normal">{t('devices.col_user')}</th>{/if}
					<th class="py-2 pr-3 font-normal">{t('devices.col_result')}</th>
					<th class="py-2 pr-3 font-normal">{t('devices.col_app')}</th>
					<th class="py-2 pr-3 font-normal">{t('devices.col_device')}</th>
					<th class="py-2 pr-3 font-normal">{t('devices.col_method')}</th>
					<th class="py-2 font-normal">{t('devices.col_place')}</th>
				</tr>
			</thead>
			<tbody>
				{#each logins as l (l.id)}
					<tr class="border-t border-white/5" data-testid="login-row">
						<td class="py-2 pr-3 tabular-nums">{formatDateTime(l.at)}</td>
						{#if showUser}
							<td class="max-w-40 truncate py-2 pr-3 {l.known_user ? '' : 'text-neutral-400 italic'}">{l.username}</td>
						{/if}
						<td class="py-2 pr-3">
							{#if l.success}
								<span class="inline-flex items-center gap-1 text-emerald-300"
									><Icon name="check" class="size-4" />{t('devices.result_ok')}</span
								>
							{:else}
								<span class="inline-flex items-center gap-1 text-red-300"
									><Icon name="close" class="size-4" />{t('devices.result_failed')}{#if l.reason}
										· {loginReason(l.reason)}{/if}{#if l.attempts > 1}
										<span class="tabular-nums" title={l.last_at ? formatDateTime(l.last_at) : undefined}
											>({t('devices.attempts', { n: l.attempts })})</span
										>{/if}</span
								>
							{/if}
						</td>
						<td class="py-2 pr-3">
							<span class="inline-flex items-center gap-1.5"
								><Icon name={appIcon(l.app)} class="size-4 text-neutral-400" />{clientName(
									l.app,
									l.platform
								)}{#if l.app_version}{` ${l.app_version}`}{/if}</span
							>
						</td>
						<td class="max-w-48 truncate py-2 pr-3 text-neutral-300">{l.device_name ?? ''}</td>
						<td class="py-2 pr-3 text-neutral-300">{loginMethod(l.method)}</td>
						<td class="py-2 text-neutral-300">{placeLabel(l.ip, l.ip_local)}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
{/if}
