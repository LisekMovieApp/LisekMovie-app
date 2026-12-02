<!--
  Faza 30 — picks a filler set (ads, trailers, idents...) for one use in a
  channel. Instead of a bare "brak" it says what is missing — no folders,
  no indexed files, no sets of this kind, sets without files — with the
  way to fix it: a link to the ads page, or creating the default sets.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import { createDefaultPresets, fillerState, presetFiles, type FillerFile, type FillerFolder, type FillerPreset } from './api';
	import { presetColor, presetsFor } from './sets';

	let {
		label,
		kind,
		value,
		presets,
		folders,
		files,
		token,
		noneLabel = t('tv_admin.filler_none'),
		onchange,
		oncreated
	}: {
		label: string;
		kind: string;
		value: string | null | undefined;
		presets: FillerPreset[];
		folders: FillerFolder[];
		files: FillerFile[];
		token: string;
		noneLabel?: string;
		onchange: (id: string | null) => void;
		/** After the default sets were created: reload the presets. */
		oncreated?: () => void;
	} = $props();

	// Faza 33: "before" lists also offer the station ident sets, with their
	// colour, kind of programme, files and folders.
	const sets = $derived(presetsFor(presets, kind));
	const chosen = $derived(sets.find((p) => p.id === value) ?? null);
	function describe(preset: FillerPreset): string {
		const count = presetFiles(preset, folders, files).length;
		const parts = [
			`${preset.icon ? `${preset.icon} ` : ''}${preset.name}`,
			t(`tv_admin.sets.for.${preset.content_kind ?? 'all'}`),
			count === 0 ? t('tv_admin.set_empty') : t('tv_admin.sets.files_n', { n: count }),
			t('tv_admin.sets.folders_n', { n: (preset.folder_ids ?? []).length })
		];
		return parts.join(' · ');
	}
	const status = $derived(fillerState(presets, folders, files, kind));
	let creating = $state(false);

	async function createDefaults() {
		creating = true;
		try {
			await createDefaultPresets(token);
			oncreated?.();
		} finally {
			creating = false;
		}
	}

	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold';
</script>

<label class="flex flex-col gap-1 text-xs text-neutral-400">
	{label}
	<span class="flex items-center gap-2">
		<span class="size-3 shrink-0 rounded-full ring-1 ring-white/20" style:background-color={chosen ? presetColor(chosen) : 'transparent'} aria-hidden="true" data-testid="set-swatch"></span>
		<select class="{field} min-w-0 flex-1" value={value ?? ''} onchange={(e) => onchange(e.currentTarget.value || null)}>
			<option value="">{noneLabel}</option>
			{#each sets as preset (preset.id)}
				<option value={preset.id}>{describe(preset)}</option>
			{/each}
		</select>
	</span>
	{#if status !== 'ok'}
		<span class="flex flex-wrap items-center gap-2 text-amber-300" data-testid="filler-state">
			{t(`tv_admin.filler_state.${status}`)}
			{#if status === 'no_sets'}
				<button type="button" class="text-gold underline disabled:opacity-50" disabled={creating} onclick={createDefaults}>{t('tv_admin.create_default_presets')}</button>
			{:else}
				<a class="text-gold underline" href={resolve('/admin/tv/fillers')}>{t('tv_admin.go_fillers')}</a>
			{/if}
		</span>
	{/if}
</label>
