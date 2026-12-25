<!--
  Faza 52 — which part of the catalogue an API key or a notification target
  sees: all libraries or the chosen ones, up to an age rating, with or
  without what has no rating.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import type { Library } from '$lib/admin/libraries';
	import { libraryLabel } from '$lib/libraries/types';
	import { AGE_LIMITS } from '$lib/users/restrictions';

	let {
		libraries,
		chosen = $bindable(),
		maxAge = $bindable(),
		blockUnrated = $bindable()
	}: {
		libraries: Library[];
		/** `null`: every library. */
		chosen: string[] | null;
		maxAge: number | null;
		blockUnrated: boolean;
	} = $props();

	const group = `catalogue-${Math.random().toString(36).slice(2, 9)}`;

	function toggle(id: string, on: boolean) {
		const rest = (chosen ?? []).filter((c) => c !== id);
		chosen = on ? [...rest, id] : rest;
	}
</script>

<fieldset class="flex flex-col gap-1.5 text-sm text-neutral-300">
	<legend class="mb-1 font-medium text-neutral-100">{t('restrictions.libraries')}</legend>
	<label class="flex items-center gap-2"
		><input type="radio" name={group} checked={chosen === null} onchange={() => (chosen = null)} />{t('restrictions.all_libraries')}</label
	>
	<label class="flex items-center gap-2"
		><input type="radio" name={group} checked={chosen !== null} onchange={() => (chosen = chosen ?? [])} />{t('restrictions.only_selected')}</label
	>
	{#if chosen !== null}
		<div class="ml-6 grid gap-1.5 sm:grid-cols-2">
			{#each libraries as library (library.id)}
				<label class="flex items-center gap-2">
					<input
						type="checkbox"
						checked={chosen.includes(library.id)}
						onchange={(e) => toggle(library.id, e.currentTarget.checked)}
					/>
					{libraryLabel(library)}
				</label>
			{/each}
		</div>
		{#if chosen.length === 0}<p role="status" class="text-xs text-amber-300">{t('catalogue_filter.nothing')}</p>{/if}
	{/if}
</fieldset>

<div class="mt-4 flex flex-col gap-2 text-sm text-neutral-300">
	<label class="flex flex-col gap-1">
		<span class="font-medium text-neutral-100">{t('restrictions.age_limit')}</span>
		<select
			class="rounded-md border border-neutral-700 bg-black px-3 py-2 text-neutral-100 focus:border-gold"
			value={maxAge === null ? '' : String(maxAge)}
			onchange={(e) => (maxAge = e.currentTarget.value === '' ? null : Number(e.currentTarget.value))}
		>
			<option value="">{t('restrictions.no_age_limit')}</option>
			{#each AGE_LIMITS as age (age)}
				<option value={String(age)}>{t(age === 0 ? 'restrictions.age_all' : 'restrictions.age_up_to', { age })}</option>
			{/each}
		</select>
	</label>
	{#if maxAge !== null}
		<label class="flex items-start gap-2">
			<input type="checkbox" class="mt-1" bind:checked={blockUnrated} />
			<span>{t('restrictions.block_unrated')}<span class="block text-xs text-neutral-500">{t('catalogue_filter.unrated_hint')}</span></span>
		</label>
	{/if}
</div>
