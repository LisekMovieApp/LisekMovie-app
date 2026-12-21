<!--
  Faza 46 — "Zarządzanie plikami" (Biblioteki): the re-upload window, how
  long "Zreuploadowano" shows, the file check schedule, upload stability,
  the "storage unavailable" threshold, automatic removal of long-missing
  items (off by default), temporary name endings; and the scan exclusions
  ("Nie dodawaj ponownie przy skanie") with "Przywróć".
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import {
		deleteExclusion,
		fetchExclusions,
		fetchFileSettings,
		filesErrorKey,
		saveFileSettings,
		type Exclusion,
		type FileSettings
	} from './api';

	let { token }: { token: string } = $props();
	let settings = $state<FileSettings | null>(null);
	let exclusions = $state<Exclusion[]>([]);
	let errorKey = $state('');
	let message = $state('');
	let saving = $state(false);
	let suffixes = $state('');

	onMount(async () => {
		try {
			settings = await fetchFileSettings(token);
			suffixes = (settings.temp_suffixes ?? []).join(' ');
			exclusions = await fetchExclusions(token);
		} catch (e) {
			errorKey = filesErrorKey(e);
		}
	});

	async function save() {
		if (!settings) return;
		saving = true;
		message = '';
		try {
			settings = await saveFileSettings(token, {
				...settings,
				temp_suffixes: suffixes.split(/[\s,]+/).filter(Boolean)
			});
			suffixes = (settings.temp_suffixes ?? []).join(' ');
			message = t('files.settings.saved');
		} catch (e) {
			message = t(filesErrorKey(e));
		} finally {
			saving = false;
		}
	}

	async function restore(x: Exclusion) {
		try {
			await deleteExclusion(token, x.library_id, x.file_path);
			exclusions = exclusions.filter(
				(e) => !(e.library_id === x.library_id && e.file_path === x.file_path)
			);
		} catch (e) {
			message = t(filesErrorKey(e));
		}
	}

	const field =
		'w-full rounded-md border border-white/15 bg-black/30 px-2 py-1.5 text-sm text-neutral-100';
</script>

<section class="rounded-xl border border-white/10 bg-surface/60 p-4" data-testid="file-settings">
	<h2 class="flex items-center gap-2 text-lg font-semibold text-neutral-100">
		<Icon name="hard_drive" class="size-5 text-gold" />{t('files.settings.title')}
	</h2>
	{#if errorKey}
		<p class="mt-3 text-sm text-red-300" role="alert">{t(errorKey)}</p>
	{:else if !settings}
		<p class="mt-3 text-sm text-neutral-400">{t('common.loading')}</p>
	{:else}
		<form
			class="mt-3 grid gap-3 sm:grid-cols-2"
			onsubmit={(e) => {
				e.preventDefault();
				void save();
			}}
		>
			<label class="text-sm text-neutral-300"
				>{t('files.settings.reupload_days')}
				<input
					type="number"
					min="1"
					max="30"
					class={field}
					bind:value={settings.reupload_days}
					data-testid="setting-reupload-days"
				/></label
			>
			<label class="text-sm text-neutral-300"
				>{t('files.settings.badge_days')}
				<input
					type="number"
					min="1"
					max="30"
					class={field}
					bind:value={settings.badge_days}
				/></label
			>
			<label class="text-sm text-neutral-300"
				>{t('files.settings.check_schedule')}
				<select class={field} bind:value={settings.check_schedule}>
					<option value="off">{t('files.settings.schedule.off')}</option>
					<option value="hourly">{t('files.settings.schedule.hourly')}</option>
					<option value="daily">{t('files.settings.schedule.daily')}</option>
				</select></label
			>
			<label class="text-sm text-neutral-300"
				>{t('files.settings.stable_seconds')}
				<input
					type="number"
					min="5"
					max="3600"
					class={field}
					bind:value={settings.stable_seconds}
				/></label
			>
			<label class="text-sm text-neutral-300"
				>{t('files.settings.mass_percent')}
				<input
					type="number"
					min="1"
					max="100"
					class={field}
					bind:value={settings.mass_percent}
				/></label
			>
			<label class="text-sm text-neutral-300"
				>{t('files.settings.mass_min')}
				<input type="number" min="1" class={field} bind:value={settings.mass_min} /></label
			>
			<label class="text-sm text-neutral-300"
				>{t('files.settings.missing_gap')}
				<input
					type="number"
					min="1"
					max="1440"
					class={field}
					bind:value={settings.missing_gap_minutes}
				/></label
			>
			<label class="text-sm text-neutral-300"
				>{t('files.settings.auto_remove')}
				<select
					class={field}
					value={settings.auto_remove_days == null ? '' : String(settings.auto_remove_days)}
					onchange={(e) => {
						const v = (e.currentTarget as HTMLSelectElement).value;
						if (settings) settings.auto_remove_days = v ? Number(v) : null;
					}}
				>
					<option value="">{t('files.settings.auto_remove_off')}</option>
					{#each [30, 60, 90, 180] as d (d)}<option value={String(d)}
							>{t('files.settings.auto_remove_days', { count: d })}</option
						>{/each}
				</select></label
			>
			<label class="text-sm text-neutral-300 sm:col-span-2"
				>{t('files.settings.temp_suffixes')}
				<input type="text" class={field} bind:value={suffixes} /></label
			>
			<p class="text-xs text-neutral-400 sm:col-span-2">{t('files.settings.hide_note')}</p>
			<div class="flex items-center gap-3 sm:col-span-2">
				<button
					type="submit"
					class="rounded-lg bg-gold px-4 py-2 text-sm font-semibold text-black hover:brightness-110 disabled:opacity-50"
					disabled={saving}
					data-testid="save-file-settings">{t('files.settings.save')}</button
				>
				{#if message}<span class="text-sm text-gold" role="status">{message}</span>{/if}
			</div>
		</form>
		<h3 class="mt-6 text-sm font-semibold text-neutral-200">{t('files.exclusions.title')}</h3>
		{#if exclusions.length === 0}
			<p class="mt-1 text-xs text-neutral-400">{t('files.exclusions.none')}</p>
		{:else}
			<ul class="mt-2 divide-y divide-white/5 text-xs" data-testid="exclusions">
				{#each exclusions as x (x.library_id + x.file_path)}
					<li class="flex flex-wrap items-center justify-between gap-2 py-2">
						<span class="min-w-0"
							><span class="text-neutral-100">{x.title}</span> ·
							<span class="text-neutral-400">{x.library_name}</span><span
								class="block font-mono break-all text-neutral-400">{x.file_path}</span
							></span
						>
						<button
							type="button"
							class="rounded-md border border-white/15 px-2 py-1 text-neutral-200 hover:border-gold hover:text-gold"
							onclick={() => restore(x)}>{t('files.exclusions.restore')}</button
						>
					</li>
				{/each}
			</ul>
		{/if}
	{/if}
</section>
