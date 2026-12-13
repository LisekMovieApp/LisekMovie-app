<!--
  Faza 37 — in the administrator's account card: the account's devices
  and sessions (end a session, sign a device out, block it) and its
  latest sign-ins, successful and failed.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { showToast } from '$lib/toast/toast.svelte';
	import DeviceList from './DeviceList.svelte';
	import LoginHistory from './LoginHistory.svelte';
	import { adminSignOutUser, adminUserDevices, type AdminDevices } from './api';

	let { userId, token, disabled = false }: { userId: string; token: string; disabled?: boolean } = $props();

	let data = $state<AdminDevices | null>(null);
	let failed = $state(false);
	let confirmAll = $state(false);

	async function load() {
		try {
			data = await adminUserDevices(token, userId);
			failed = false;
		} catch {
			failed = true;
		}
	}

	async function signOutAll() {
		try {
			const r = await adminSignOutUser(token, userId);
			showToast('success', t('devices.signed_out_n', { count: r.sessions }));
			confirmAll = false;
			await load();
		} catch {
			showToast('error', t('devices.action_failed'));
		}
	}

	onMount(load);
</script>

<section class="mt-8 border-t border-white/10 pt-6" aria-labelledby="user-devices-{userId}">
	<h3 id="user-devices-{userId}" class="mb-3 flex items-center gap-2 text-lg">
		<Icon name="monitor" class="size-5 text-gold" />{t('devices.admin_open')}
	</h3>
	{#if failed}
		<p class="text-sm text-red-300" role="alert">
			{t('devices.load_failed')}
			<button type="button" class="ml-2 underline" onclick={load}>{t('common.retry')}</button>
		</p>
	{:else if !data}
		<div class="h-20 animate-pulse rounded-xl bg-white/5" aria-busy="true"></div>
	{:else}
		<fieldset {disabled}>
			<DeviceList {token} devices={data.devices} admin onchange={load} />
			{#if data.devices.some((d) => d.sessions.length > 0)}
				<div class="mt-3 flex flex-wrap items-center gap-2 text-sm">
					{#if confirmAll}
						<button type="button" class="rounded-lg border border-red-300/50 px-3 py-1.5 text-red-200" onclick={signOutAll}
							>{t('devices.confirm')}</button
						>
						<button type="button" class="rounded-lg border border-white/15 px-3 py-1.5" onclick={() => (confirmAll = false)}
							>{t('devices.cancel')}</button
						>
					{:else}
						<button type="button" class="inline-flex items-center gap-1.5 rounded-lg border border-white/15 px-3 py-1.5" onclick={() => (confirmAll = true)}>
							<Icon name="logout" class="size-4" />{t('devices.sign_out_all')}
						</button>
					{/if}
				</div>
			{/if}
		</fieldset>
		<h4 class="mt-6 mb-2 text-sm font-medium text-neutral-300">{t('devices.logins_title')}</h4>
		<LoginHistory logins={data.logins} />
	{/if}
</section>
