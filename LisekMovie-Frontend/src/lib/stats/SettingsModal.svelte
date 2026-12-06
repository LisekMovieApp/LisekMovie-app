<!--
  Faza 35 — settings of the statistics: the time zone of days and hours
  (empty: the server's), pseudonyms instead of names and avatars (for
  screenshots), and how long detailed sessions are kept (the daily and
  hourly totals stay).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Modal from '$lib/components/Modal.svelte';
	import { saveSettings, type StatsSettings } from './api';
	import { errorKey } from './loader.svelte';

	let {
		token,
		settings,
		effectiveZone,
		onclose,
		onsaved
	}: {
		token: string;
		settings: StatsSettings;
		effectiveZone: string;
		onclose: () => void;
		onsaved: (s: StatsSettings) => void;
	} = $props();

	// The form starts from the saved values; later changes of the prop do not reset what is being edited.
	const initial = (() => settings)();
	let timezone = $state(initial.timezone ?? '');
	let anonymize = $state(initial.anonymize);
	let keepAll = $state(initial.retention_days == null);
	let days = $state(initial.retention_days ?? 365);
	let busy = $state(false);
	let error = $state<string | null>(null);
	const zones = (() => {
		try {
			return Intl.supportedValuesOf('timeZone');
		} catch {
			return ['UTC', 'Europe/Warsaw'];
		}
	})();
	const dirty = $derived(
		timezone !== (initial.timezone ?? '') ||
			anonymize !== initial.anonymize ||
			(keepAll ? null : days) !== (initial.retention_days ?? null)
	);

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		error = null;
		try {
			const saved = await saveSettings(token, {
				timezone: timezone || null,
				anonymize,
				retention_days: keepAll ? null : Math.round(days)
			});
			onsaved(saved);
			onclose();
		} catch (e) {
			error = errorKey(e);
		} finally {
			busy = false;
		}
	}
</script>

<Modal title={t('analytics.settings')} size="md" {dirty} {busy} {onclose} onsubmit={submit}>
	<div class="flex flex-col gap-5 text-sm">
		<label class="flex flex-col gap-1.5">
			<span class="font-medium">{t('analytics.set.timezone')}</span>
			<select
				bind:value={timezone}
				class="rounded-md border border-white/15 bg-black px-2.5 py-2 text-neutral-100 focus:border-gold focus:outline-none"
			>
				<option value="">{t('analytics.set.timezone_server', { zone: effectiveZone })}</option>
				{#each zones as zone (zone)}<option value={zone}>{zone}</option>{/each}
			</select>
			<span class="text-xs text-neutral-400">{t('analytics.set.timezone_hint')}</span>
		</label>
		<label class="flex items-start gap-2.5">
			<input type="checkbox" class="mt-0.5 accent-gold" bind:checked={anonymize} />
			<span>
				<span class="block font-medium">{t('analytics.set.anonymize')}</span>
				<span class="block text-xs text-neutral-400">{t('analytics.set.anonymize_hint')}</span>
			</span>
		</label>
		<fieldset class="flex flex-col gap-2">
			<legend class="mb-1 font-medium">{t('analytics.set.retention')}</legend>
			<label class="flex items-center gap-2"
				><input
					type="radio"
					class="accent-gold"
					name="retention"
					checked={keepAll}
					onchange={() => (keepAll = true)}
				/>{t('analytics.set.keep_all')}</label
			>
			<label class="flex flex-wrap items-center gap-2">
				<input
					type="radio"
					class="accent-gold"
					name="retention"
					checked={!keepAll}
					onchange={() => (keepAll = false)}
				/>
				{t('analytics.set.keep_days_before')}
				<input
					type="number"
					min="30"
					max="3650"
					bind:value={days}
					disabled={keepAll}
					aria-label={t('analytics.set.days')}
					class="w-24 rounded-md border border-white/15 bg-black px-2 py-1 text-neutral-100 focus:border-gold focus:outline-none disabled:opacity-50"
				/>
				{t('analytics.set.keep_days_after')}
			</label>
			<span class="text-xs text-neutral-400">{t('analytics.set.retention_hint')}</span>
		</fieldset>
		{#if error}<p role="alert" class="text-red-300">{t(error)}</p>{/if}
	</div>
	{#snippet footer()}
		<div class="flex justify-end gap-2">
			<button
				type="button"
				class="rounded-md border border-white/15 px-3 py-1.5 text-neutral-200 hover:border-gold"
				onclick={onclose}
				disabled={busy}>{t('admin.cancel')}</button
			>
			<button
				type="submit"
				class="rounded-md bg-gold px-3 py-1.5 font-medium text-black hover:bg-gold-dim disabled:opacity-50"
				disabled={busy || (!keepAll && (days < 30 || days > 3650))}
				>{busy ? t('admin.saving') : t('admin.save')}</button
			>
		</div>
	{/snippet}
</Modal>
