<!--
  Faza 37 — devices of one account with their sessions: the app's icon
  and name, the device name, version, system, last activity and place
  (shortened address or "sieć lokalna"), "To urządzenie" for the one in
  use. The owner renames a device and signs it out; an administrator
  ends sessions and blocks or unblocks a device. Destructive actions
  ask inline first (no browser dialogs).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import { formatDateTime } from '$lib/stats/format';
	import {
		adminSignOutDevice,
		adminSignOutSession,
		blockDevice,
		renameDevice,
		signOutDevice,
		DevicesError,
		type DeviceEntry
	} from './api';
	import { appIcon, clientName, deviceTitle, placeLabel, platformName, loginMethod } from './labels';

	let {
		token,
		devices,
		currentDevice = null,
		admin = false,
		onchange
	}: {
		token: string;
		devices: DeviceEntry[];
		currentDevice?: string | null;
		admin?: boolean;
		onchange: () => void;
	} = $props();

	let busy = $state<string | null>(null);
	let confirming = $state<{ id: string; action: 'sign_out' | 'block' } | null>(null);
	let editing = $state<string | null>(null);
	let draft = $state('');

	async function run(id: string, work: () => Promise<unknown>, done?: string) {
		busy = id;
		try {
			const result = await work();
			const count = (result as { sessions?: number } | undefined)?.sessions;
			showToast('success', done ?? t('devices.signed_out_n', { count: count ?? 0 }));
			confirming = null;
			editing = null;
			onchange();
		} catch (error) {
			const code = error instanceof DevicesError ? error.code : '';
			showToast('error', code === 'network_error' ? t('errors.network_error') : t('devices.action_failed'));
		} finally {
			busy = null;
		}
	}

	function startRename(d: DeviceEntry) {
		editing = d.id;
		draft = d.name;
	}

	const sorted = $derived(
		[...devices].sort((a, b) => Number(b.id === currentDevice) - Number(a.id === currentDevice))
	);
</script>

{#if devices.length === 0}
	<p class="text-sm text-neutral-400">{t('devices.empty')}</p>
{:else}
	<ul class="flex flex-col gap-3" aria-label={t('devices.title')}>
		{#each sorted as d (d.id)}
			{@const title = deviceTitle(d)}
			{@const active = d.sessions.length > 0}
			<li
				class="rounded-xl border p-4 {d.id === currentDevice
					? 'border-gold/40 bg-gold/[0.06]'
					: 'border-white/10 bg-white/[0.03]'}"
				data-testid="device"
			>
				<div class="flex flex-wrap items-start gap-3">
					<span
						class="flex size-10 shrink-0 items-center justify-center rounded-lg {d.blocked
							? 'bg-red-500/15 text-red-300'
							: 'bg-white/10 text-gold'}"
					>
						<Icon name={appIcon(d.app)} class="size-5" />
					</span>
					<div class="min-w-0 flex-1">
						<p class="flex flex-wrap items-center gap-2 font-medium text-white">
							<span class="truncate">{title}</span>
							{#if d.id === currentDevice}
								<span class="rounded-full bg-gold/20 px-2 py-0.5 text-xs text-gold">{t('devices.this_device')}</span>
							{/if}
							{#if d.blocked}
								<span class="rounded-full bg-red-500/15 px-2 py-0.5 text-xs text-red-300">{t('devices.blocked')}</span>
							{:else if !active}
								<span class="rounded-full bg-white/10 px-2 py-0.5 text-xs text-neutral-400">{t('devices.no_session')}</span>
							{/if}
						</p>
						<p class="mt-0.5 text-sm text-neutral-300">
							{[
								clientName(d.app, d.platform, d.guessed),
								d.app_version ? t('devices.version', { version: d.app_version }) : '',
								d.os_version ? `${platformName(d.platform)} ${d.os_version}` : platformName(d.platform),
								d.arch ?? ''
							]
								.filter(Boolean)
								.join(' · ')}
						</p>
						<p class="mt-0.5 text-xs text-neutral-400">
							{t('devices.last_active', { when: formatDateTime(d.last_seen_at) })} · {placeLabel(
								d.last_ip,
								d.last_ip_local
							)}
						</p>
						{#if admin && d.sessions.length}
							<ul class="mt-2 flex flex-col gap-1 text-xs text-neutral-400">
								{#each d.sessions as s (s.id)}
									<li class="flex flex-wrap items-center gap-2">
										<span
											>{formatDateTime(s.created_at)} · {loginMethod(s.login_method)} · {s.refreshing
												? t('devices.session_refreshing')
												: t('devices.session_legacy')} · {t('devices.session_ends', {
												when: formatDateTime(s.expires_at)
											})}</span
										>
										<button
											type="button"
											class="rounded border border-white/15 px-1.5 py-0.5 hover:border-red-300/60 hover:text-red-200"
											disabled={busy === s.id}
											onclick={() => run(s.id, () => adminSignOutSession(token, s.id))}
											>{t('devices.revoke_session')}</button
										>
									</li>
								{/each}
							</ul>
						{/if}
					</div>
				</div>

				{#if editing === d.id}
					<form
						class="mt-3 flex flex-wrap items-end gap-2"
						onsubmit={(e) => {
							e.preventDefault();
							void run(d.id, () => renameDevice(token, d.id, draft.trim()), t('devices.renamed'));
						}}
					>
						<label class="flex min-w-48 flex-1 flex-col gap-1 text-xs text-neutral-400">
							{t('devices.rename_label')}
							<input
								class="rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-white focus:border-gold"
								maxlength="64"
								bind:value={draft}
								placeholder={d.reported_name || t('devices.rename_placeholder')}
							/>
						</label>
						<button type="submit" class="act primary" disabled={busy === d.id}>{t('devices.rename_save')}</button>
						{#if d.name}
							<button
								type="button"
								class="act"
								onclick={() => run(d.id, () => renameDevice(token, d.id, ''), t('devices.renamed'))}
								>{t('devices.rename_reset')}</button
							>
						{/if}
						<button type="button" class="act" onclick={() => (editing = null)}>{t('devices.cancel')}</button>
					</form>
				{:else if confirming?.id === d.id}
					<div class="mt-3 flex flex-wrap items-center gap-2 rounded-lg bg-red-500/10 p-3 text-sm" role="alert">
						<p class="flex-1 text-red-100">
							{confirming.action === 'block'
								? t('devices.block_confirm', { name: title })
								: t('devices.sign_out_confirm', { name: title })}
						</p>
						<button
							type="button"
							class="act danger"
							disabled={busy === d.id}
							onclick={() =>
								confirming?.action === 'block'
									? run(d.id, () => blockDevice(token, d.id, true), t('devices.blocked_done'))
									: run(d.id, () => (admin ? adminSignOutDevice(token, d.id) : signOutDevice(token, d.id)))}
							>{t('devices.confirm')}</button
						>
						<button type="button" class="act" onclick={() => (confirming = null)}>{t('devices.cancel')}</button>
					</div>
				{:else}
					<div class="mt-3 flex flex-wrap gap-2">
						{#if !admin}
							<button type="button" class="act" onclick={() => startRename(d)}>
								<Icon name="pencil" class="size-4" />{t('devices.rename')}
							</button>
						{/if}
						{#if active && d.id !== currentDevice}
							<button type="button" class="act" onclick={() => (confirming = { id: d.id, action: 'sign_out' })}>
								<Icon name="logout" class="size-4" />{t('devices.sign_out')}
							</button>
						{/if}
						{#if admin}
							{#if d.blocked}
								<button
									type="button"
									class="act"
									disabled={busy === d.id}
									onclick={() => run(d.id, () => blockDevice(token, d.id, false), t('devices.unblocked_done'))}
								>
									<Icon name="lock" class="size-4" />{t('devices.unblock')}
								</button>
							{:else}
								<button type="button" class="act" onclick={() => (confirming = { id: d.id, action: 'block' })}>
									<Icon name="lock" class="size-4" />{t('devices.block')}
								</button>
							{/if}
						{/if}
					</div>
				{/if}
			</li>
		{/each}
	</ul>
{/if}

<style>
	.act {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
		border: 1px solid rgb(255 255 255 / 0.15);
		border-radius: 0.5rem;
		padding: 0.4rem 0.75rem;
		font-size: 0.8rem;
		color: rgb(229 229 229);
		transition:
			background-color 120ms,
			border-color 120ms;
	}
	.act:hover:not(:disabled) {
		border-color: var(--color-gold);
	}
	.act:disabled {
		opacity: 0.5;
	}
	.act.primary {
		border-color: var(--color-gold);
		background: var(--color-gold);
		color: #111;
	}
	.act.danger:hover:not(:disabled) {
		border-color: rgb(252 165 165 / 0.6);
		color: rgb(254 202 202);
	}
</style>
