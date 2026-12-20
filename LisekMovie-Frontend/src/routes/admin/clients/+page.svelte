<!--
  Faza 37 — Admin → Aplikacje: how the server introduces itself to the
  apps (name, id, local network announcement), the version policy per app
  (minimum = sign-in refused with a message and a link; recommended = a
  hint), and what the sign-in log keeps (days, whole addresses or
  shortened, a notification about new devices, device names in
  anonymised statistics).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import { clientSettings, saveClientSettings, DevicesError, type ClientSettings } from '$lib/devices/api';
	import { appIcon, appLabel } from '$lib/devices/labels';
	import { policyFromRows, rowsFromPolicy, type PolicyRow } from '$lib/devices/policy';

	const token = $derived(getSessionCookieClientSide() ?? '');
	let settings = $state<ClientSettings | null>(null);
	let rows = $state<PolicyRow[]>([]);
	let failed = $state(false);
	let busy = $state(false);
	let invalid = $state(false);

	async function load() {
		try {
			settings = await clientSettings(token);
			rows = rowsFromPolicy(settings.client_versions as Record<string, Record<string, string>>);
			failed = false;
		} catch {
			failed = true;
		}
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (!settings) return;
		busy = true;
		invalid = false;
		try {
			settings = await saveClientSettings(token, {
				server_name: settings.server_name,
				client_versions: policyFromRows(rows),
				discovery_enabled: settings.discovery_enabled,
				login_retention_days: settings.login_retention_days,
				store_full_ip: settings.store_full_ip,
				notify_new_device: settings.notify_new_device,
				stats_hide_devices: settings.stats_hide_devices
			});
			rows = rowsFromPolicy(settings.client_versions as Record<string, Record<string, string>>);
			showToast('success', t('clients_admin.saved'));
		} catch (e) {
			if (e instanceof DevicesError && e.status === 400) invalid = true;
			else showToast('error', t('devices.action_failed'));
		} finally {
			busy = false;
		}
	}

	onMount(load);
</script>

<main class="mx-auto max-w-4xl">
	<h1 class="flex items-center gap-2 text-2xl font-semibold">
		<Icon name="monitor_smartphone" class="size-6 shrink-0 text-gold" />{t('clients_admin.title')}
	</h1>
	<p class="mt-1 mb-6 text-sm text-neutral-400">{t('clients_admin.hint')}</p>

	{#if failed}
		<p class="text-red-300" role="alert">
			{t('devices.load_failed')}
			<button type="button" class="ml-2 underline" onclick={load}>{t('common.retry')}</button>
		</p>
	{:else if !settings}
		<div class="h-40 animate-pulse rounded-xl bg-white/5" aria-busy="true"></div>
	{:else}
		<form onsubmit={save} class="flex flex-col gap-6">
			<fieldset class="card" disabled={busy}>
				<label>
					{t('clients_admin.server_name')}
					<input maxlength="64" bind:value={settings.server_name} />
					<span class="hint">{t('clients_admin.server_name_hint')}</span>
				</label>
				<p class="mt-3 text-xs text-neutral-400">
					{`${t('clients_admin.server_id')}: `}<code class="text-neutral-300">{settings.server_id}</code>
				</p>
				<label class="check mt-4">
					<input type="checkbox" bind:checked={settings.discovery_enabled} />
					<span>{t('clients_admin.discovery')}<span class="hint">{t('clients_admin.discovery_hint')}</span></span>
				</label>
			</fieldset>

			<fieldset class="card" disabled={busy}>
				<legend class="text-lg font-medium">{t('clients_admin.versions_title')}</legend>
				<p class="mb-4 text-sm text-neutral-400">{t('clients_admin.versions_hint')}</p>
				<div class="flex flex-col gap-4">
					{#each rows as row (row.app)}
						<div class="rounded-xl border border-white/10 p-4" data-testid="policy-{row.app}">
							<p class="mb-3 flex items-center gap-2 font-medium">
								<Icon name={appIcon(row.app)} class="size-5 text-gold" />{appLabel(row.app)}
							</p>
							<div class="grid gap-3 sm:grid-cols-2">
								<label>{t('clients_admin.min')}<input bind:value={row.min} maxlength="32" inputmode="decimal" /></label>
								<label
									>{t('clients_admin.recommended')}<input bind:value={row.recommended} maxlength="32" inputmode="decimal" /></label
								>
								<label class="sm:col-span-2">{t('clients_admin.url')}<input type="url" bind:value={row.url} maxlength="300" /></label>
								<label class="sm:col-span-2">{t('clients_admin.message')}<input bind:value={row.message} maxlength="300" /></label>
							</div>
						</div>
					{/each}
				</div>
				{#if invalid}<p class="mt-3 text-sm text-red-300" role="alert">{t('clients_admin.invalid')}</p>{/if}
			</fieldset>

			<fieldset class="card" disabled={busy}>
				<label class="max-w-xs">
					{t('clients_admin.retention')}
					<input type="number" min="7" max="3650" bind:value={settings.login_retention_days} />
				</label>
				<label class="check mt-4"><input type="checkbox" bind:checked={settings.store_full_ip} /><span>{t('clients_admin.full_ip')}</span></label>
				<label class="check mt-2"><input type="checkbox" bind:checked={settings.notify_new_device} /><span>{t('clients_admin.notify')}</span></label>
				<label class="check mt-2"
					><input type="checkbox" bind:checked={settings.stats_hide_devices} /><span>{t('clients_admin.hide_devices')}</span></label
				>
			</fieldset>

			<div><button class="primary" disabled={busy}>{t('clients_admin.save')}</button></div>
		</form>
	{/if}
</main>

<style>
	.card {
		border: 1px solid rgb(255 255 255 / 0.1);
		border-radius: 1rem;
		background: rgb(255 255 255 / 0.03);
		padding: 1.25rem;
	}
	label {
		display: block;
		font-size: 0.875rem;
		color: rgb(212 212 212);
	}
	label.check {
		display: flex;
		align-items: flex-start;
		gap: 0.6rem;
	}
	.hint {
		display: block;
		margin-top: 0.2rem;
		font-size: 0.75rem;
		color: rgb(163 163 163);
	}
	input:not([type='checkbox']) {
		display: block;
		width: 100%;
		margin-top: 0.35rem;
		border: 1px solid #404040;
		border-radius: 0.5rem;
		padding: 0.55rem 0.7rem;
		background: #111;
		color: white;
	}
	input[type='checkbox'] {
		margin-top: 0.2rem;
		accent-color: var(--color-gold);
	}
	button.primary {
		border: 1px solid var(--color-gold);
		border-radius: 0.5rem;
		background: var(--color-gold);
		padding: 0.55rem 1.1rem;
		font-weight: 500;
		color: #111;
	}
	button:disabled {
		opacity: 0.5;
	}
	input:focus-visible,
	button:focus-visible {
		outline: 2px solid var(--color-gold);
		outline-offset: 2px;
	}
</style>
