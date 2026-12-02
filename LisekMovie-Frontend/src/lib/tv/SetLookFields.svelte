<!--
  Faza 33 — a filler set's colour (picker, ready palette, #RRGGBB field with
  a contrast warning), icon, description, the kind of programme it is for
  and its place in the list.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import type { FillerPreset } from './api';
	import { CONTENT_KINDS, PALETTE, lowContrast, presetColor, textOn, validHex } from './sets';

	let { value, onchange }: { value: FillerPreset; onchange: (next: FillerPreset) => void } = $props();

	// What is typed in the field (follows the set; edited by hand in between).
	let hex = $derived(value.color ?? '');
	const shown = $derived(presetColor(value));
	const hexBad = $derived(hex.trim() !== '' && !validHex(hex));

	function set(patch: Partial<FillerPreset>) {
		onchange({ ...value, ...patch });
	}
	function typed(next: string) {
		hex = next;
		if (next.trim() === '') set({ color: null });
		else if (validHex(next)) set({ color: next.trim().toUpperCase() });
	}

	const field = 'rounded-md border border-neutral-700 bg-black px-3 py-2 text-sm text-neutral-100 focus:border-gold';
</script>

<fieldset class="grid gap-3 sm:col-span-2 sm:grid-cols-2" data-testid="set-look">
	<legend class="text-sm text-neutral-300">{t('tv_admin.sets.look')}</legend>
	<div class="flex flex-col gap-2 sm:col-span-2">
		<span class="text-sm text-neutral-300">{t('tv_admin.sets.color')}</span>
		<div class="flex flex-wrap items-center gap-2">
			<input type="color" class="h-9 w-12 rounded-md border border-neutral-700 bg-black" value={shown} aria-label={t('tv_admin.sets.color_picker')} onchange={(e) => typed(e.currentTarget.value.toUpperCase())} />
			{#each PALETTE as color (color)}
				<button type="button" class="size-7 rounded-full ring-offset-2 ring-offset-black {shown === color ? 'ring-2 ring-white' : 'ring-1 ring-white/20'}" style:background-color={color} aria-label={t('tv_admin.sets.color_pick', { color })} aria-pressed={shown === color} onclick={() => typed(color)}></button>
			{/each}
			<input class="{field} w-28 font-mono" maxlength="7" placeholder={shown} aria-label={t('tv_admin.sets.color_hex')} value={hex} oninput={(e) => typed(e.currentTarget.value)} aria-invalid={hexBad} />
			<span class="rounded px-2 py-1 text-xs font-medium" style:background-color={shown} style:color={textOn(shown)}>{value.icon ? `${value.icon} ` : ''}{value.name || t('tv_admin.sets.sample')}</span>
		</div>
		{#if hexBad}<span class="text-xs text-red-400">{t('tv_admin.sets.color_invalid')}</span>{/if}
		{#if !hexBad && lowContrast(shown)}<span class="text-xs text-amber-300">{t('tv_admin.sets.color_dark')}</span>{/if}
		{#if !value.color}<span class="text-xs text-neutral-500">{t('tv_admin.sets.color_default')}</span>{/if}
	</div>
	<label class="flex flex-col gap-1 text-sm text-neutral-300">
		{t('tv_admin.sets.for_label')}
		<select class={field} value={value.content_kind ?? 'all'} onchange={(e) => set({ content_kind: e.currentTarget.value })}>
			{#each CONTENT_KINDS as kind (kind)}<option value={kind}>{t(`tv_admin.sets.for.${kind}`)}</option>{/each}
		</select>
		<span class="text-xs text-neutral-500">{t('tv_admin.sets.for_hint')}</span>
	</label>
	<label class="flex flex-col gap-1 text-sm text-neutral-300">
		{t('tv_admin.sets.icon')}
		<input class={field} maxlength="8" value={value.icon ?? ''} oninput={(e) => set({ icon: e.currentTarget.value || null })} />
	</label>
	<label class="flex flex-col gap-1 text-sm text-neutral-300 sm:col-span-2">
		{t('tv_admin.sets.description')}
		<input class={field} maxlength="300" value={value.description ?? ''} oninput={(e) => set({ description: e.currentTarget.value || null })} />
	</label>
	<label class="flex flex-col gap-1 text-sm text-neutral-300">
		{t('tv_admin.sets.sort_order')}
		<input type="number" min="-1000" max="1000" class={field} value={value.sort_order ?? 0} oninput={(e) => set({ sort_order: Math.round(Number(e.currentTarget.value) || 0) })} />
	</label>
</fieldset>
