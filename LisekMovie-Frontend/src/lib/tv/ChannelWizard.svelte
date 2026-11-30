<!--
  Faza 27 — "Nowy kanał" step by step: name and number, what it plays, a
  ready template for the schedule, the ads, a summary. It creates the
  channel with its default schedule through the ordinary API; everything
  can be changed afterwards in the channel's schedule.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import {
		QUALITIES,
		TEMPLATES,
		browserTimezone,
		createChannel,
		errorCode,
		rebuildChannel,
		saveSlots,
		searchSources,
		templateSlots,
		timezones,
		type FillerPreset,
		type SourceHit,
		type Template
	} from '$lib/tv/api';

	let {
		token,
		presets,
		onclose,
		oncreated
	}: { token: string; presets: FillerPreset[]; onclose: () => void; oncreated: (id: string) => void } = $props();

	const STEPS = ['basics', 'source', 'template', 'ads', 'summary'] as const;
	let step = $state(0);
	let name = $state('');
	let number = $state('');
	let timezone = $state(browserTimezone());
	let quality = $state('720p');
	let query = $state('');
	let hits = $state<SourceHit[]>([]);
	let searching = $state(false);
	let source = $state<SourceHit | null>(null);
	let template = $state<Template>('series_247');
	let post = $state<string | null>(null);
	let mid = $state<string | null>(null);
	let busy = $state(false);
	let errorKey = $state<string | null>(null);
	let timer: ReturnType<typeof setTimeout> | undefined;

	const zones = timezones();
	const postPresets = $derived(presets.filter((p) => p.kind === 'post'));
	const midPresets = $derived(presets.filter((p) => p.kind === 'mid'));
	const canGoOn = $derived(
		step === 0 ? name.trim().length > 0 && name.trim().length <= 100 : step === 1 ? source !== null : true
	);

	function onSearch() {
		clearTimeout(timer);
		if (query.trim().length < 2) {
			hits = [];
			return;
		}
		timer = setTimeout(async () => {
			searching = true;
			try {
				hits = await searchSources(token, query.trim());
			} catch {
				hits = [];
			} finally {
				searching = false;
			}
		}, 250);
	}

	function choose(hit: SourceHit) {
		source = hit;
		// A film plays once in a loop; a series suits the 24/7 template.
		if (hit.kind === 'movie' || hit.kind === 'library' || hit.kind === 'filter') template = 'movies_ads';
		else template = 'series_247';
	}

	async function create() {
		if (!source || busy) return;
		busy = true;
		errorKey = null;
		try {
			const channel = await createChannel(token, {
				name: name.trim(),
				number: number.trim(),
				group_title: null,
				enabled: true,
				timezone,
				quality,
				fallback_filler_id: null,
				keep_running: false
			});
			await saveSlots(token, channel.id, templateSlots(template, source, { post, mid: template === 'movies_ads' ? mid : null }));
			await rebuildChannel(token, channel.id, 'reset').catch(() => undefined);
			oncreated(channel.id);
		} catch (error) {
			const code = errorCode(error);
			errorKey = code === 'number_taken' ? 'tv_admin.errors.number_taken' : code === 'invalid_number' ? 'tv_admin.errors.invalid_number' : 'tv_admin.errors.save_failed';
		} finally {
			busy = false;
		}
	}

	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold';
	const button = 'rounded-md border border-neutral-700 px-3 py-1.5 text-sm text-neutral-200 hover:border-gold-dim disabled:opacity-50';
</script>

<div class="fixed inset-0 z-50 grid place-items-center bg-black/70 p-4" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
	<div class="w-full max-w-2xl rounded-xl border border-white/10 bg-base p-5 shadow-2xl" role="dialog" aria-modal="true" aria-labelledby="wizard-title">
		<div class="flex items-center justify-between gap-3">
			<h2 id="wizard-title" class="text-xl font-semibold text-neutral-100">{t('tv_admin.wizard_title')}</h2>
			<button type="button" class="text-sm text-neutral-400 hover:text-gold" onclick={onclose}>{t('tv_admin.cancel')}</button>
		</div>
		<ol class="mt-3 flex flex-wrap gap-2 text-xs" aria-label={t('tv_admin.wizard_steps')}>
			{#each STEPS as s, i (s)}
				<li class="rounded-full px-3 py-1 {i === step ? 'bg-gold text-black' : i < step ? 'bg-white/10 text-neutral-200' : 'bg-white/5 text-neutral-500'}">
					{t(`tv_admin.wizard_step.${s}`)}
				</li>
			{/each}
		</ol>

		<div class="mt-4 min-h-56">
			{#if step === 0}
				<div class="grid gap-3 sm:grid-cols-2">
					<label class="flex flex-col gap-1 text-sm text-neutral-300 sm:col-span-2">
						{t('tv_admin.field_name')}
						<input class={field} maxlength="100" bind:value={name} />
					</label>
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.field_number')}
						<input class={field} maxlength="8" bind:value={number} placeholder={t('tv_admin.number_auto')} inputmode="decimal" />
					</label>
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.field_quality')}
						<select class={field} bind:value={quality}>
							{#each QUALITIES as q (q)}<option value={q}>{q}</option>{/each}
						</select>
					</label>
					<label class="flex flex-col gap-1 text-sm text-neutral-300 sm:col-span-2">
						{t('tv_admin.field_timezone')}
						<select class={field} bind:value={timezone}>
							{#each zones as zone (zone)}<option value={zone}>{zone}</option>{/each}
						</select>
					</label>
					<p class="text-xs text-neutral-500 sm:col-span-2">{t('tv_admin.wizard_logo_later')}</p>
				</div>
			{:else if step === 1}
				<label class="flex flex-col gap-1 text-sm text-neutral-300">
					{t('tv_admin.wizard_source')}
					<input class={field} type="search" bind:value={query} oninput={onSearch} placeholder={t('tv_admin.search_placeholder')} />
				</label>
				{#if source}
					<p class="mt-2 text-sm text-gold">{t('tv_admin.wizard_chosen', { title: source.title })}</p>
				{/if}
				{#if searching}
					<p class="mt-2 text-xs text-neutral-500">{t('tv_admin.searching')}</p>
				{:else if hits.length > 0}
					<ul class="mt-2 max-h-56 overflow-y-auto rounded-md ring-1 ring-white/10">
						{#each hits as hit (hit.kind + hit.id)}
							<li>
								<button type="button" class="flex w-full items-center gap-3 px-3 py-2 text-left text-sm hover:bg-white/5 {source?.id === hit.id ? 'bg-white/10' : ''}" onclick={() => choose(hit)}>
									<span class="rounded bg-white/10 px-2 py-0.5 text-xs text-neutral-300">{t(`tv_admin.kind.${hit.kind}`)}</span>
									<span class="min-w-0 flex-1 truncate text-neutral-100">{hit.title}</span>
								</button>
							</li>
						{/each}
					</ul>
				{:else if query.trim().length >= 2}
					<p class="mt-2 text-xs text-neutral-500">{t('tv_admin.no_hits')}</p>
				{/if}
			{:else if step === 2}
				<div class="grid gap-2 sm:grid-cols-2">
					{#each TEMPLATES as tpl (tpl)}
						<button
							type="button"
							aria-pressed={template === tpl}
							class="rounded-lg border p-3 text-left {template === tpl ? 'border-gold bg-white/10' : 'border-white/10 hover:border-gold-dim'}"
							onclick={() => (template = tpl)}
						>
							<span class="block font-medium text-neutral-100">{t(`tv_admin.template.${tpl}.name`)}</span>
							<span class="mt-1 block text-xs text-neutral-400">{t(`tv_admin.template.${tpl}.hint`)}</span>
						</button>
					{/each}
				</div>
			{:else if step === 3}
				<div class="grid gap-3">
					<label class="flex flex-col gap-1 text-sm text-neutral-300">
						{t('tv_admin.wizard_post')}
						<select class={field} bind:value={post}>
							<option value={null}>{t('tv_admin.filler_none')}</option>
							{#each postPresets as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
						</select>
					</label>
					{#if template === 'movies_ads'}
						<label class="flex flex-col gap-1 text-sm text-neutral-300">
							{t('tv_admin.wizard_mid')}
							<select class={field} bind:value={mid}>
								<option value={null}>{t('tv_admin.filler_none')}</option>
								{#each midPresets as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
							</select>
						</label>
					{/if}
					{#if postPresets.length === 0}<p class="text-xs text-neutral-500">{t('tv_admin.wizard_no_presets')}</p>{/if}
				</div>
			{:else}
				<dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
					<dt class="text-neutral-400">{t('tv_admin.field_name')}</dt>
					<dd class="text-neutral-100">{name.trim()} {number.trim() ? `(${number.trim()})` : ''}</dd>
					<dt class="text-neutral-400">{t('tv_admin.wizard_source')}</dt>
					<dd class="text-neutral-100">{source?.title ?? ''}</dd>
					<dt class="text-neutral-400">{t('tv_admin.wizard_step.template')}</dt>
					<dd class="text-neutral-100">{t(`tv_admin.template.${template}.name`)}</dd>
					<dt class="text-neutral-400">{t('tv_admin.wizard_post')}</dt>
					<dd class="text-neutral-100">{presets.find((p) => p.id === post)?.name ?? t('tv_admin.filler_none')}</dd>
				</dl>
				<p class="mt-3 text-xs text-neutral-500">{t('tv_admin.wizard_summary_hint')}</p>
				{#if errorKey}<p role="alert" class="mt-2 text-sm text-red-400">{t(errorKey)}</p>{/if}
			{/if}
		</div>

		<div class="mt-4 flex justify-between gap-2">
			<button type="button" class={button} disabled={step === 0 || busy} onclick={() => (step -= 1)}>{t('tv_admin.wizard_back')}</button>
			{#if step < STEPS.length - 1}
				<button type="button" class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black disabled:opacity-50" disabled={!canGoOn} onclick={() => (step += 1)}>
					{t('tv_admin.wizard_next')}
				</button>
			{:else}
				<button type="button" class="rounded-md bg-gold px-4 py-2 text-sm font-medium text-black disabled:opacity-50" disabled={busy || !source} onclick={create}>
					{busy ? t('tv_admin.saving') : t('tv_admin.wizard_create')}
				</button>
			{/if}
		</div>
	</div>
</div>
