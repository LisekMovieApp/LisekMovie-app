<!--
  Faza 37 — "Moje urządzenia" in the profile settings: every app and
  browser signed in to this account, renaming, signing one out and
  "Wyloguj wszystkie inne".
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import DeviceList from './DeviceList.svelte';
	import { myDevices, signOutOthers, type MyDevices } from './api';

	let data = $state<MyDevices | null>(null);
	let failed = $state(false);
	let confirmAll = $state(false);
	let busy = $state(false);
	const token = $derived(getSessionCookieClientSide() ?? '');

	async function load() {
		try {
			data = await myDevices(token);
			failed = false;
		} catch {
			failed = true;
		}
	}

	async function others() {
		busy = true;
		try {
			const result = await signOutOthers(token);
			showToast('success', t('devices.signed_out_n', { count: result.sessions }));
			confirmAll = false;
			await load();
		} catch {
			showToast('error', t('devices.action_failed'));
		} finally {
			busy = false;
		}
	}

	const others_active = $derived(
		(data?.devices ?? []).some((d) => d.id !== data?.current_device && d.sessions.length > 0)
	);

	onMount(load);
</script>

<section class="card" aria-labelledby="devices-heading">
	<h2 id="devices-heading" class="card-title">
		<Icon name="monitor" class="size-5 text-gold" />
		{t('devices.title')}
	</h2>
	<p class="mb-4 text-sm text-neutral-400">{t('devices.hint')}</p>
	{#if failed}
		<p class="text-sm text-red-300" role="alert">
			{t('devices.load_failed')}
			<button type="button" class="ml-2 underline" onclick={load}>{t('common.retry')}</button>
		</p>
	{:else if !data}
		<div class="h-24 animate-pulse rounded-xl bg-white/5" aria-busy="true"></div>
	{:else}
		<DeviceList {token} devices={data.devices} currentDevice={data.current_device ?? null} onchange={load} />
		{#if others_active}
			<div class="mt-4 flex flex-wrap items-center gap-2">
				{#if confirmAll}
					<span class="text-sm text-red-100">{t('devices.sign_out_others_confirm')}</span>
					<button type="button" class="btn danger" disabled={busy} onclick={others}>{t('devices.confirm')}</button>
					<button type="button" class="btn" onclick={() => (confirmAll = false)}>{t('devices.cancel')}</button>
				{:else}
					<button type="button" class="btn danger" onclick={() => (confirmAll = true)}>
						<Icon name="logout" class="size-4" />{t('devices.sign_out_others')}
					</button>
				{/if}
			</div>
		{/if}
	{/if}
</section>

<style>
	.card {
		margin-bottom: 1.5rem;
		border: 1px solid rgb(255 255 255 / 0.1);
		border-radius: 1rem;
		background: linear-gradient(180deg, rgb(255 255 255 / 0.04), rgb(255 255 255 / 0.015));
		padding: 1.5rem;
	}
	.card-title {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		margin-bottom: 0.5rem;
		font-size: 1.15rem;
		font-weight: 600;
	}
	.btn {
		display: inline-flex;
		align-items: center;
		gap: 0.45rem;
		border: 1px solid #525252;
		border-radius: 0.5rem;
		padding: 0.55rem 0.9rem;
		font-size: 0.875rem;
		font-weight: 500;
	}
	.btn:disabled {
		opacity: 0.5;
	}
	.btn.danger:not(:disabled):hover {
		border-color: rgb(252 165 165 / 0.6);
		color: rgb(254 202 202);
	}
</style>
