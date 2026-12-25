<!--
  Faza 26/27 — ads and bumpers: folders of video files on the server (scanned
  for durations) with a category (ad, trailer, station ident, sign-off),
  each ad's weight and campaign (dates, days, hours), and presets that say
  how they are used — before, inside or after a programme, as an ad break
  of a set length, to fill the tail of a slot, as the station ident, or
  when a channel has nothing to play.
-->
<script lang="ts">
	import Icon from '$lib/components/Icon.svelte';
	import { onMount } from 'svelte';
	import { getLocale, t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import {
		FILLER_CATEGORIES,
		FILLER_KINDS,
		FILLER_MODES,
		PICK_MODES,
		WEEKDAYS,
		addFolder,
		dayOn,
		fileProblem,
		fileSettings,
		hasCampaign,
		toggleDay,
		updateFillerFile,
		blankPreset,
		deleteFolder,
		deletePreset,
		errorCode,
		fetchFolderFiles,
		fetchFolders,
		fetchPresets,
		formatLength,
		normalizePreset,
		savePreset,
		scanFolder,
		setFolderEnabled,
		createDefaultPresets,
		fetchFolderProblems,
		problemKey,
		setFilesCategory,
		type FillerProblem,
		type FillerFile,
		type FillerFileSettings,
		type FillerFolder,
		type FillerPreset,
		presetFiles,
		previewPreset,
		fetchAllFiles
	} from '$lib/tv/api';
	import SetLookFields from '$lib/tv/SetLookFields.svelte';
	import { exportSets, groupSets, importSets, presetColor, textOn } from '$lib/tv/sets';
	import type { components } from '$lib/api/schema';

	let token = '';
	let editingFile = $state<{ id: string; settings: FillerFileSettings } | null>(null);
	const editProblem = $derived(editingFile ? fileProblem(editingFile.settings) : null);
	let folders = $state<FillerFolder[]>([]);
	let presets = $state<FillerPreset[]>([]);
	let loading = $state(true);
	let errorKey = $state<string | null>(null);
	let path = $state('');
	let opened = $state<{ id: string; files: FillerFile[]; problems: FillerProblem[] } | null>(null);
	/** Faza 30: files chosen for a category change. */
	let chosen = $state<string[]>([]);
	let bulkCategory = $state('ad');
	let creatingDefaults = $state(false);
	const totalMs = $derived(folders.reduce((sum, f) => sum + (f.total_ms ?? 0), 0));
	const totalFiles = $derived(folders.reduce((sum, f) => sum + f.file_count, 0));

	async function applyCategory(category: string | null) {
		if (!opened || chosen.length === 0) return;
		try {
			await setFilesCategory(token, chosen, category);
			const id = opened.id;
			opened = { ...opened, files: await fetchFolderFiles(token, id).catch(() => opened?.files ?? []) };
			chosen = [];
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		}
	}

	async function defaults() {
		creatingDefaults = true;
		try {
			await createDefaultPresets(token);
			await load();
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		} finally {
			creatingDefaults = false;
		}
	}

	async function rescan(folder: FillerFolder) {
		await scanFolder(token, folder.id).catch(() => (errorKey = 'tv_admin.errors.save_failed'));
		await load();
		if (opened?.id === folder.id) opened = null;
	}
	let confirmingId = $state<string | null>(null);
	let form = $state<FillerPreset | null>(null);

	async function load() {
		try {
			[folders, presets, allFiles] = await Promise.all([fetchFolders(token), fetchPresets(token), fetchAllFiles(token).catch(() => allFiles)]);
		} catch {
			errorKey = 'admin.load_failed';
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void load();
		// A new folder is scanned in the background.
		const timer = setInterval(() => void load(), 5000);
		return () => clearInterval(timer);
	});

	async function add(event: SubmitEvent) {
		event.preventDefault();
		errorKey = null;
		try {
			await addFolder(token, path.trim());
			path = '';
			await load();
		} catch (error) {
			const code = errorCode(error);
			errorKey = code === 'folder_exists' ? 'tv_admin.errors.folder_exists' : code === 'invalid_path' ? 'tv_admin.errors.invalid_path' : 'tv_admin.errors.save_failed';
		}
	}

	async function toggleFiles(folder: FillerFolder) {
		if (opened?.id === folder.id) {
			opened = null;
			return;
		}
		chosen = [];
		const [files, problems] = await Promise.all([fetchFolderFiles(token, folder.id).catch(() => []), fetchFolderProblems(token, folder.id).catch(() => [])]);
		opened = { id: folder.id, files, problems };
	}

	async function removeFolder(folder: FillerFolder) {
		if (confirmingId !== folder.id) {
			confirmingId = folder.id;
			return;
		}
		confirmingId = null;
		await deleteFolder(token, folder.id).catch(() => (errorKey = 'tv_admin.errors.delete_failed'));
		await load();
	}

	async function toggleFolder(folder: FillerFolder) {
		await setFolderEnabled(token, folder.id, !folder.enabled).catch(() => (errorKey = 'tv_admin.errors.save_failed'));
		await load();
	}

	async function setCategory(folder: FillerFolder, category: string) {
		await setFolderEnabled(token, folder.id, folder.enabled, category).catch(() => (errorKey = 'tv_admin.errors.save_failed'));
		await load();
	}

	function editFile(file: FillerFile) {
		editingFile = editingFile?.id === file.id ? null : { id: file.id, settings: fileSettings(file) };
	}

	async function saveFile() {
		if (!editingFile || editProblem || !opened) return;
		errorKey = null;
		try {
			const saved = await updateFillerFile(token, editingFile.id, {
				...editingFile.settings,
				campaign_from: editingFile.settings.campaign_from || null,
				campaign_to: editingFile.settings.campaign_to || null,
				campaign_time_from: editingFile.settings.campaign_time_from || null,
				campaign_time_to: editingFile.settings.campaign_time_to || null
			});
			opened = { ...opened, files: opened.files.map((f) => (f.id === saved.id ? saved : f)) };
			editingFile = null;
		} catch {
			errorKey = 'tv_admin.errors.save_failed';
		}
	}

	function toggleCategoryIn(category: string) {
		if (!form) return;
		const list = form.categories ?? [];
		form = { ...form, categories: list.includes(category) ? list.filter((c) => c !== category) : [...list, category] };
	}

	function folderNote(folder: FillerFolder): string | null {
		const error = folder.last_error;
		if (!error) return null;
		if (error === 'folder_missing') return t('tv_admin.folder_missing');
		if (error.startsWith('unreadable_files:')) return t('tv_admin.folder_unreadable', { count: error.split(':')[1] });
		return error;
	}

	async function submitPreset(event: SubmitEvent) {
		event.preventDefault();
		if (!form) return;
		errorKey = null;
		try {
			await savePreset(token, normalizePreset({ ...form, name: form.name.trim(), min_gap: Math.round(form.min_gap ?? 1) }));
			form = null;
			await load();
		} catch (error) {
			errorKey = errorCode(error) === 'name_taken' ? 'tv_admin.errors.name_taken' : 'tv_admin.errors.save_failed';
		}
	}

	async function removePreset(preset: FillerPreset) {
		if (!preset.id) return;
		if (confirmingId !== preset.id) {
			confirmingId = preset.id;
			return;
		}
		confirmingId = null;
		await deletePreset(token, preset.id).catch(() => (errorKey = 'tv_admin.errors.delete_failed'));
		await load();
	}

	function toggleFolderIn(id: string) {
		if (!form) return;
		const ids = form.folder_ids ?? [];
		form = { ...form, folder_ids: ids.includes(id) ? ids.filter((i) => i !== id) : [...ids, id] };
	}

	// ---- Faza 33: duplicate, the next draws, export / import of sets ----------
	let previews = $state<Record<string, components['schemas']['PreviewPick'][] | 'loading' | 'failed'>>({});
	let importNotes = $state<{ key: string; params: Record<string, string> }[]>([]);
	let allFiles = $state<FillerFile[]>([]);

	function duplicate(preset: FillerPreset) {
		const taken = new Set(presets.map((p) => p.name.toLowerCase()));
		let name = t('tv_admin.sets.copy_name', { name: preset.name });
		for (let n = 2; taken.has(name.toLowerCase()); n++) name = t('tv_admin.sets.copy_name_n', { name: preset.name, n });
		form = { ...preset, id: undefined, name: name.slice(0, 100) };
	}

	async function showPreview(preset: FillerPreset) {
		if (!preset.id) return;
		if (previews[preset.id] && previews[preset.id] !== 'failed') {
			const { [preset.id]: _gone, ...rest } = previews;
			previews = rest;
			return;
		}
		previews = { ...previews, [preset.id]: 'loading' };
		try {
			previews = { ...previews, [preset.id]: await previewPreset(token, preset.id, 10) };
		} catch {
			previews = { ...previews, [preset.id]: 'failed' };
		}
	}

	function download() {
		const blob = new Blob([JSON.stringify(exportSets(presets, folders), null, 2)], { type: 'application/json' });
		const link = document.createElement('a');
		link.href = URL.createObjectURL(blob);
		link.download = 'lisek-filler-sets.json';
		link.click();
		setTimeout(() => URL.revokeObjectURL(link.href), 1000);
	}

	async function upload(file: File | undefined) {
		if (!file) return;
		importNotes = [];
		errorKey = null;
		try {
			if (file.size > 1_000_000) throw new Error('too_large');
			const { sets, warnings } = importSets(JSON.parse(await file.text()), folders, presets);
			let saved = 0;
			for (const set of sets) {
				try {
					await savePreset(token, normalizePreset(set));
					saved++;
				} catch {
					warnings.push({ key: 'tv_admin.sets.import_failed', params: { name: set.name } });
				}
			}
			importNotes = [{ key: 'tv_admin.sets.imported', params: { count: String(saved) } }, ...warnings];
			await load();
		} catch {
			errorKey = 'tv_admin.sets.import_invalid';
		}
	}

	const grouped = $derived(groupSets(presets));
	const SET_EDGE = '4px';

	const when = (iso: string | null | undefined) =>
		iso ? new Date(iso).toLocaleString(getLocale(), { dateStyle: 'short', timeStyle: 'short' }) : t('tv_admin.never_scanned');
	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold';
	const button = 'rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim disabled:opacity-50';
</script>

<svelte:head><title>{t('tv_admin.tab_fillers')} · LisekMovie</title></svelte:head>

<main class="min-h-screen bg-base px-4 py-8 md:px-8">
	<div class="mx-auto max-w-5xl">
		<h1 class="text-2xl font-semibold text-neutral-100">{t('tv_admin.tab_fillers')}</h1>
		<p class="mt-1 text-sm text-neutral-400">{t('tv_admin.fillers_hint')}</p>
		{#if errorKey}<p role="alert" class="mt-3 text-sm text-red-400">{t(errorKey)}</p>{/if}

		<section class="mt-6" aria-label={t('tv_admin.folders')}>
			<div class="flex flex-wrap items-baseline justify-between gap-2">
				<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.folders')}</h2>
				{#if folders.length > 0}<p class="text-xs text-neutral-400" data-testid="filler-totals">{t('tv_admin.filler_totals', { count: totalFiles, length: formatLength(totalMs) })}</p>{/if}
			</div>
			<p class="text-xs text-neutral-500">{t('tv_admin.subfolder_hint')}</p>
			<form onsubmit={add} class="mt-2 flex flex-col gap-2 sm:flex-row">
				<input class="{field} flex-1" bind:value={path} placeholder={t('tv_admin.folder_placeholder')} aria-label={t('tv_admin.folder_path')} />
				<button type="submit" disabled={path.trim() === ''} class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim disabled:opacity-50">
					{t('tv_admin.add_folder')}
				</button>
			</form>
			{#if loading}
				<p class="mt-3 text-sm text-neutral-400">{t('admin.loading')}</p>
			{:else if folders.length === 0}
				<p class="mt-3 text-sm text-neutral-400">{t('tv_admin.no_folders')}</p>
			{:else}
				<ul class="mt-3 flex flex-col gap-2">
					{#each folders as folder (folder.id)}
						<li class="rounded-lg border border-white/10 bg-surface/60 p-3 {folder.enabled ? '' : 'opacity-60'}">
							<div class="flex flex-wrap items-center gap-3">
								<div class="min-w-0 flex-1">
									<p class="truncate font-mono text-sm text-neutral-100">{folder.path}</p>
									<p class="text-xs text-neutral-400">
										{t('tv_admin.file_count', { count: folder.file_count })} · {formatLength(folder.total_ms ?? 0)} · {when(folder.scanned_at)}
										{#if (folder.problem_count ?? 0) > 0}<span class="text-amber-400"> · {t('tv_admin.problem_count', { count: folder.problem_count })}</span>{/if}
									</p>
									{#if folderNote(folder)}<p class="text-xs text-amber-400">{folderNote(folder)}</p>{/if}
								</div>
								<select
									class="rounded-md border border-neutral-700 bg-black py-1.5 pr-8 pl-2 text-sm text-neutral-100"
									aria-label={t('tv_admin.folder_category')}
									value={folder.category}
									onchange={(e) => setCategory(folder, e.currentTarget.value)}
								>
									{#each FILLER_CATEGORIES as category (category)}<option value={category}>{t(`tv_admin.category.${category}`)}</option>{/each}
								</select>
								<button type="button" class={button} onclick={() => toggleFiles(folder)}>{t('tv_admin.files')}</button>
								<button type="button" class={button} onclick={() => rescan(folder)}>{t('tv_admin.rescan')}</button>
								<button type="button" class={button} onclick={() => toggleFolder(folder)}>
									{folder.enabled ? t('tv_admin.disable') : t('tv_admin.enable')}
								</button>
								<button type="button" class="{button} {confirmingId === folder.id ? 'border-red-500 text-red-300' : ''}" onclick={() => removeFolder(folder)}>
									{confirmingId === folder.id ? t('tv_admin.confirm_delete') : t('tv_admin.delete')}
								</button>
							</div>
							{#if opened?.id === folder.id}
								{#if opened.files.length > 0}
									<div class="mt-3 flex flex-wrap items-center gap-2 text-xs text-neutral-300">
										<label class="flex items-center gap-1"><input type="checkbox" checked={chosen.length === opened.files.length} onchange={(e) => (chosen = e.currentTarget.checked ? (opened?.files ?? []).map((f) => f.id) : [])} />{t('tv_admin.select_all')}</label>
										<span class="text-neutral-500">{t('tv_admin.selected', { count: chosen.length })}</span>
										<select class="rounded-md border border-neutral-700 bg-black py-1 pr-8 pl-2 text-xs text-neutral-100" bind:value={bulkCategory} aria-label={t('tv_admin.bulk_category')}>
											{#each FILLER_CATEGORIES as category (category)}<option value={category}>{t(`tv_admin.category.${category}`)}</option>{/each}
										</select>
										<button type="button" class={button} disabled={chosen.length === 0} onclick={() => applyCategory(bulkCategory)}>{t('tv_admin.set_category')}</button>
										<button type="button" class={button} disabled={chosen.length === 0} onclick={() => applyCategory(null)}>{t('tv_admin.auto_category')}</button>
									</div>
								{/if}
								<ul class="mt-2 max-h-96 overflow-y-auto rounded bg-black/30 p-2 text-xs text-neutral-300">
									{#each opened.files as file (file.id)}
										<li class="border-b border-white/5 py-1 last:border-0">
											<div class="flex items-center justify-between gap-3">
												<input type="checkbox" aria-label={file.path} checked={chosen.includes(file.id)} onchange={(e) => (chosen = e.currentTarget.checked ? [...chosen, file.id] : chosen.filter((id) => id !== file.id))} />
												<span class="inline-flex text-emerald-400" title={t('tv_admin.state_indexed')}><Icon name="check" class="size-4" /></span>
												<span class="min-w-0 flex-1 truncate font-mono">{file.path}</span>
												<span class="rounded bg-white/10 px-1.5 py-0.5 {file.category_manual ? 'text-gold' : 'text-neutral-400'}" title={file.category_manual ? t('tv_admin.category_manual') : t('tv_admin.category_auto')}>{t(`tv_admin.category.${file.effective_category}`)}</span>
												{#if file.weight !== 1}<span class="text-gold">{t('tv_admin.weight_short', { weight: file.weight })}</span>{/if}
												{#if hasCampaign(fileSettings(file))}<span class="text-sky-300">{t('tv_admin.campaign_short')}</span>{/if}
												<span class="whitespace-nowrap text-neutral-500">{formatLength(file.duration_ms)}</span>
												<button type="button" class="text-neutral-400 hover:text-gold" onclick={() => editFile(file)}>{t('tv_admin.edit')}</button>
											</div>
											{#if editingFile?.id === file.id}
												{@const f = editingFile.settings}
												<div class="mt-2 grid gap-2 rounded border border-white/10 p-2 sm:grid-cols-3">
													<label class="flex flex-col gap-1">
														{t('tv_admin.file_weight')}
														<input type="number" min="1" max="100" step="1" class={field} bind:value={editingFile.settings.weight} />
													</label>
													<label class="flex flex-col gap-1">
														{t('tv_admin.campaign_from')}
														<input type="date" class={field} bind:value={editingFile.settings.campaign_from} />
													</label>
													<label class="flex flex-col gap-1">
														{t('tv_admin.campaign_to')}
														<input type="date" class={field} bind:value={editingFile.settings.campaign_to} />
													</label>
													<label class="flex flex-col gap-1">
														{t('tv_admin.campaign_time_from')}
														<input type="time" class={field} bind:value={editingFile.settings.campaign_time_from} />
													</label>
													<label class="flex flex-col gap-1">
														{t('tv_admin.campaign_time_to')}
														<input type="time" class={field} bind:value={editingFile.settings.campaign_time_to} />
													</label>
													<div class="flex flex-wrap items-end gap-1" role="group" aria-label={t('tv_admin.slot_days')}>
														{#each WEEKDAYS as wd, d (wd)}
															<button
																type="button"
																aria-pressed={dayOn(f.campaign_days, d)}
																class="rounded px-2 py-1 {dayOn(f.campaign_days, d) ? 'bg-gold text-black' : 'bg-white/5 text-neutral-400'}"
																onclick={() => editingFile && (editingFile.settings.campaign_days = toggleDay(f.campaign_days, d))}
															>{t(`tv_admin.day.${wd}`)}</button>
														{/each}
													</div>
													<p class="text-neutral-500 sm:col-span-3">{t('tv_admin.campaign_hint')}</p>
													{#if editProblem}<p class="text-red-400 sm:col-span-3">{t(editProblem)}</p>{/if}
													<div class="flex gap-2 sm:col-span-3">
														<button type="button" class="rounded-md bg-gold px-3 py-1 font-medium text-black disabled:opacity-50" disabled={!!editProblem} onclick={saveFile}>{t('tv_admin.save')}</button>
														<button type="button" class={button} onclick={() => (editingFile = null)}>{t('tv_admin.cancel')}</button>
													</div>
												</div>
											{/if}
										</li>
									{:else}
										<li>{t('tv_admin.no_files')}</li>
									{/each}
									{#each opened.problems as problem (problem.path)}
										<li class="flex items-center gap-3 border-b border-white/5 py-1 text-red-300 last:border-0">
											<span class="inline-flex" title={t('tv_admin.state_error')}><Icon name="close" class="size-4" /></span>
											<span class="min-w-0 flex-1 truncate font-mono">{problem.path}</span>
											<span class="whitespace-nowrap">{t(problemKey(problem.reason))}</span>
										</li>
									{/each}
								</ul>
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
		</section>

		<section class="mt-10" aria-label={t('tv_admin.presets')}>
			<div class="flex items-center justify-between gap-3">
				<h2 class="text-lg font-semibold text-neutral-100">{t('tv_admin.presets')}</h2>
				<div class="flex flex-wrap gap-2">
					<button type="button" class={button} disabled={creatingDefaults} onclick={defaults}>{t('tv_admin.create_default_presets')}</button>
					<button type="button" class={button} onclick={() => (form = blankPreset())}>{t('tv_admin.add_preset')}</button>
					<button type="button" class={button} disabled={presets.length === 0} onclick={download}>{t('tv_admin.sets.export')}</button>
					<label class="{button} cursor-pointer">{t('tv_admin.sets.import')}<input type="file" accept="application/json,.json" class="sr-only" onchange={(e) => upload(e.currentTarget.files?.[0])} /></label>
				</div>
			</div>
			<p class="text-xs text-neutral-500">{t('tv_admin.presets_hint')}</p>
			{#if importNotes.length > 0}
				<ul class="mt-2 rounded-md border border-white/10 p-2 text-xs text-neutral-300" role="status">
					{#each importNotes as note, i (i)}<li>{t(note.key, note.params)}</li>{/each}
				</ul>
			{/if}
			{#if presets.length === 0 && !loading}
				<p class="mt-2 rounded-md border border-amber-400/30 bg-amber-400/10 p-3 text-sm text-amber-200" data-testid="no-presets">{t('tv_admin.no_presets_hint')}</p>
			{/if}

			{#if form}
				<form onsubmit={submitPreset} class="mt-3 grid gap-3 rounded-lg border border-white/10 bg-surface/60 p-4 sm:grid-cols-2">
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.preset_name')}
						<input class={field} bind:value={form.name} maxlength="100" required />
					</label>
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.preset_kind')}
						<select class={field} bind:value={form.kind}>
							{#each FILLER_KINDS as kind (kind)}<option value={kind}>{t(`tv_admin.preset_kinds.${kind}`)}</option>{/each}
						</select>
					</label>
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.preset_mode')}
						<select class={field} bind:value={form.mode} onchange={() => form && (form = normalizePreset(form))}>
							{#each FILLER_MODES as mode (mode)}<option value={mode}>{t(`tv_admin.preset_modes.${mode}`)}</option>{/each}
						</select>
					</label>
					{#if form.mode === 'count'}
						<label class="flex flex-col gap-1 text-sm text-neutral-300">
							{t('tv_admin.preset_count')}
							<input type="number" min="1" max="50" class={field} bind:value={form.count} />
						</label>
					{:else if form.mode === 'duration'}
						<label class="flex flex-col gap-1 text-sm text-neutral-300">
							{t('tv_admin.preset_seconds')}
							<input type="number" min="1" max="86400" class={field} bind:value={form.duration_seconds} />
						</label>
					{:else if form.mode === 'block'}
						<label class="flex flex-col gap-1 text-sm text-neutral-300">
							{t('tv_admin.preset_block_seconds')}
							<input type="number" min="5" max="3600" class={field} bind:value={form.duration_seconds} />
							<span class="text-xs text-neutral-500">{t('tv_admin.preset_block_hint')}</span>
						</label>
					{:else}
						<label class="flex flex-col gap-1 text-sm text-neutral-300">
							{t('tv_admin.preset_pad')}
							<input type="number" min="1" max="240" class={field} bind:value={form.pad_minutes} />
						</label>
					{/if}
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.preset_pick')}
						<select class={field} bind:value={form.pick}>
							{#each PICK_MODES as pick (pick)}<option value={pick}>{t(`tv_admin.pick.${pick}`)}</option>{/each}
						</select>
					</label>
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.preset_min_gap')}
						<input type="number" min="0" max="20" step="1" class={field} bind:value={form.min_gap} />
						<span class="text-xs text-neutral-500">{t('tv_admin.preset_min_gap_hint')}</span>
					</label>
					<fieldset class="sm:col-span-2">
						<legend class="text-sm text-neutral-300">{t('tv_admin.preset_categories')}</legend>
						<div class="mt-1 flex flex-wrap gap-3">
							{#each FILLER_CATEGORIES as category (category)}
								<label class="flex items-center gap-2 text-sm text-neutral-300">
									<input type="checkbox" checked={(form.categories ?? []).includes(category)} onchange={() => toggleCategoryIn(category)} />
									{t(`tv_admin.category.${category}`)}
								</label>
							{/each}
						</div>
					</fieldset>
					<fieldset class="sm:col-span-2">
						<legend class="text-sm text-neutral-300">{t('tv_admin.preset_folders')}</legend>
						<div class="mt-1 flex flex-wrap gap-3">
							{#each folders as folder (folder.id)}
								<label class="flex items-center gap-2 text-sm text-neutral-300">
									<input type="checkbox" checked={(form.folder_ids ?? []).includes(folder.id)} onchange={() => toggleFolderIn(folder.id)} />
									<span class="font-mono text-xs">{folder.path}</span>
								</label>
							{:else}
								<span class="text-xs text-neutral-500">{t('tv_admin.no_folders')}</span>
							{/each}
						</div>
					</fieldset>
					<SetLookFields value={form} onchange={(next) => (form = next)} />
					<div class="flex gap-2 sm:col-span-2">
						<button type="submit" class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black hover:bg-gold-dim">{t('tv_admin.save')}</button>
						<button type="button" class={button} onclick={() => (form = null)}>{t('tv_admin.cancel')}</button>
					</div>
				</form>
			{/if}

			{#each grouped as group (group.kind)}
				<h3 class="mt-4 text-sm font-semibold text-neutral-300" data-testid="set-group">{t(`tv_admin.sets.group.${group.kind}`)}</h3>
				<ul class="mt-2 flex flex-col gap-2">
					{#each group.sets as preset (preset.id)}
						{@const color = presetColor(preset)}
						{@const preview = preset.id ? previews[preset.id] : undefined}
						<li class="rounded-lg border border-white/10 bg-surface/60 p-3" style:border-left-color={color} style:border-left-width={SET_EDGE} data-testid="set-row">
							<div class="flex flex-wrap items-center gap-3">
								<span class="size-3 shrink-0 rounded-full" style:background-color={color} aria-hidden="true"></span>
								<div class="min-w-0 flex-1">
									<p class="flex flex-wrap items-center gap-2 font-medium text-neutral-100">
										{#if preset.icon}<span aria-hidden="true">{preset.icon}</span>{/if}{preset.name}
										<span class="rounded px-1.5 py-0.5 text-[11px] font-semibold" style:background-color={color} style:color={textOn(color)}>{t(`tv_admin.sets.for.${preset.content_kind ?? 'all'}`)}</span>
									</p>
									{#if preset.description}<p class="text-xs text-neutral-300">{preset.description}</p>{/if}
									<p class="text-xs text-neutral-400">
										{t(`tv_admin.preset_kinds.${preset.kind}`)} · {t(`tv_admin.preset_modes.${preset.mode}`)}
										{#if preset.mode === 'count'}: {preset.count}{:else if preset.mode === 'duration' || preset.mode === 'block'}: {`${preset.duration_seconds} s`}{:else}: {`${preset.pad_minutes} min`}{/if}
										· {t(`tv_admin.pick.${preset.pick ?? 'shuffle'}`)}
										· {t('tv_admin.folder_count', { count: (preset.folder_ids ?? []).length })}
										· {t('tv_admin.sets.files_n', { n: presetFiles(preset, folders, allFiles).length })}
										{#each preset.categories ?? [] as category (category)} · {t(`tv_admin.category.${category}`)}{/each}
									</p>
								</div>
								<button type="button" class={button} aria-expanded={!!preview} onclick={() => showPreview(preset)}>{t('tv_admin.sets.preview')}</button>
								<button type="button" class={button} onclick={() => duplicate(preset)}>{t('tv_admin.sets.duplicate')}</button>
								<button type="button" class={button} onclick={() => (form = { ...preset })}>{t('tv_admin.edit')}</button>
								<button type="button" class="{button} {confirmingId === preset.id ? 'border-red-500 text-red-300' : ''}" onclick={() => removePreset(preset)}>
									{confirmingId === preset.id ? t('tv_admin.confirm_delete') : t('tv_admin.delete')}
								</button>
							</div>
							{#if preview === 'loading'}
								<p class="mt-2 text-xs text-neutral-500">{t('tv_admin.sets.preview_loading')}</p>
							{:else if preview === 'failed'}
								<p class="mt-2 text-xs text-red-400">{t('tv_admin.sets.preview_failed')}</p>
							{:else if preview}
								<ol class="mt-2 list-inside list-decimal text-xs text-neutral-300" data-testid="set-preview">
									{#each preview as pick, i (i)}<li>{pick.title} <span class="text-neutral-500 tabular-nums">({formatLength(pick.duration_ms)})</span></li>{:else}<li class="list-none text-amber-300">{t('tv_admin.set_empty')}</li>{/each}
								</ol>
							{/if}
						</li>
					{/each}
				</ul>
			{:else}
				<p class="mt-3 text-sm text-neutral-400">{t('tv_admin.no_presets')}</p>
			{/each}
		</section>
	</div>
</main>
