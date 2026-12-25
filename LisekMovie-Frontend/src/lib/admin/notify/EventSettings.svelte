<!--
  Faza 52 — how changes become events (grouping, first scans, records of the
  games), how long they are kept, and where messages may go at all.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { getLocale, t } from '$lib/i18n';
	import { NotifyError, saveSettings, type IntegrationSettings } from './api';

	const EXAMPLE_SITE = 'https://lisek.example.com';

	let { token, settings, onsaved }: { token: string; settings: IntegrationSettings; onsaved: (s: IntegrationSettings) => void } = $props();

	let form = $state(untrack(() => $state.snapshot(settings) as IntegrationSettings));
	let busy = $state(false);
	let note = $state<{ ok: boolean; text: string } | null>(null);

	async function save(event: SubmitEvent) {
		event.preventDefault();
		busy = true;
		note = null;
		try {
			form = await saveSettings(token, form);
			onsaved(form);
			note = { ok: true, text: t('notify.settings.saved') };
		} catch (e) {
			note = { ok: false, text: (e instanceof NotifyError && e.text(getLocale())) || t('notify.failed') };
		} finally {
			busy = false;
		}
	}

	function period(name: string, on: boolean) {
		const rest = form.events.record_periods.filter((p) => p !== name);
		form.events.record_periods = on ? [...rest, name] : rest;
	}

	const field = 'w-full rounded-md border border-neutral-700 bg-black px-3 py-2 text-neutral-100 focus:border-gold';
	const label = 'flex flex-col gap-1 text-sm text-neutral-300';
	const check = 'flex items-start gap-2 text-sm text-neutral-300';
	const box = 'rounded-lg border border-white/10 bg-surface/60 p-4';
	const heading = 'mb-3 text-sm font-semibold text-neutral-100';
</script>

<form onsubmit={save} class="flex flex-col gap-4">
	<div class={box}>
		<h3 class={heading}>{t('notify.settings.places')}</h3>
		<label class={check}>
			<input type="checkbox" class="mt-1" bind:checked={form.messages.allow_local} />
			<span>{t('notify.settings.allow_local')}<span class="block text-xs text-amber-300">{t('notify.settings.allow_local_hint')}</span></span>
		</label>
		<div class="mt-4 grid gap-4 sm:grid-cols-2">
			<label class={label}>{t('notify.settings.public_url')}<input class={field} type="url" placeholder={EXAMPLE_SITE} value={form.messages.public_url ?? ''} oninput={(e) => (form.messages.public_url = e.currentTarget.value || null)} /><span class="text-xs text-neutral-500">{t('notify.settings.public_url_hint')}</span></label>
			<label class={label}>{t('notify.settings.log_days')}<input class={field} type="number" min="1" max="365" bind:value={form.messages.log_days} /></label>
		</div>
	</div>
	<div class={box}>
		<h3 class={heading}>{t('notify.settings.grouping')}</h3>
		<div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
			<label class={label}>{t('notify.settings.window')}<input class={field} type="number" min="0" max="3600" bind:value={form.events.window_seconds} /></label>
			<label class={label}>{t('notify.settings.details_wait')}<input class={field} type="number" min="0" max="3600" bind:value={form.events.details_wait_seconds} /></label>
			<label class={label}>{t('notify.settings.summary_over')}<input class={field} type="number" min="1" max="200" bind:value={form.events.summary_over} /></label>
			<label class={label}>{t('notify.settings.retention')}<input class={field} type="number" min="1" max="365" bind:value={form.events.retention_days} /></label>
		</div>
		<label class="{check} mt-4"><input type="checkbox" class="mt-1" bind:checked={form.events.skip_first_scan} />{t('notify.settings.skip_first_scan')}</label>
		<label class="{check} mt-2"><input type="checkbox" class="mt-1" bind:checked={form.messages.weekly_digest} />{t('notify.settings.weekly')}</label>
	</div>
	<div class={box}>
		<h3 class={heading}>{t('notify.settings.games')}</h3>
		<div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
			<label class={label}>{t('notify.settings.record_merge')}<input class={field} type="number" min="0" max="3600" bind:value={form.events.record_merge_seconds} /></label>
			<label class={label}>{t('notify.settings.record_cooldown')}<input class={field} type="number" min="0" max="86400" bind:value={form.events.record_cooldown_seconds} /></label>
			<label class={label}>{t('notify.settings.record_gain')}<input class={field} type="number" min="1" bind:value={form.events.record_min_gain} /></label>
			<label class={label}>{t('notify.settings.record_score')}<input class={field} type="number" min="0" bind:value={form.events.record_min_score} /></label>
			<label class={label}>{t('notify.settings.rare')}<input class={field} type="number" min="0" max="100" step="0.1" bind:value={form.events.rare_percent} /></label>
		</div>
		<div class="mt-4 flex flex-wrap gap-4">
			{#each ['all', 'week', 'today'] as p (p)}
				<label class={check}><input type="checkbox" class="mt-1" checked={form.events.record_periods.includes(p)} onchange={(e) => period(p, e.currentTarget.checked)} />{t(`notify.settings.period.${p}`)}</label>
			{/each}
		</div>
		<label class="{check} mt-2"><input type="checkbox" class="mt-1" bind:checked={form.events.announce_first_record} />{t('notify.settings.first_record')}</label>
	</div>
	<div class="flex items-center gap-3">
		<button type="submit" disabled={busy} class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim disabled:opacity-50">{t('admin.save')}</button>
		{#if note}<p role={note.ok ? 'status' : 'alert'} class="text-sm {note.ok ? 'text-gold' : 'text-red-400'}">{note.text}</p>{/if}
	</div>
</form>
