<!--
  Faza 27 — the channel logo on screen: a 16:9 mock-up with the logo in
  the chosen corner (click a corner to move it), sliders for size,
  opacity and margin, and the timing (delay after the programme starts,
  disappearing before its end, fade). The server draws it the same way,
  over programmes only.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { WATERMARK_CORNERS, watermarkBox, type Watermark } from '$lib/tv/api';

	let { value = $bindable(), logoSrc = null }: { value: Watermark; logoSrc?: string | null } = $props();

	const box = $derived(watermarkBox(value));
	const field =
		'rounded-md border border-neutral-700 bg-black px-2 py-1.5 text-sm text-neutral-100 focus:border-gold';
	const cornerPlace: Record<string, string> = {
		top_left: 'left-0 top-0',
		top_right: 'right-0 top-0',
		bottom_left: 'bottom-0 left-0',
		bottom_right: 'bottom-0 right-0'
	};
</script>

<fieldset class="flex flex-col gap-3 rounded-lg border border-white/10 p-3">
	<legend class="px-1 text-sm text-neutral-300">{t('tv_admin.wm_title')}</legend>
	<label class="flex items-center gap-2 text-sm text-neutral-300">
		<input type="checkbox" bind:checked={value.enabled} />
		{t('tv_admin.wm_enabled')}
	</label>
	<p class="text-xs text-neutral-500">{t('tv_admin.wm_hint')}</p>
	<div class="grid gap-4 md:grid-cols-2 {value.enabled ? '' : 'opacity-50'}">
		<div>
			<div
				class="relative aspect-video w-full overflow-hidden rounded-md bg-gradient-to-br from-neutral-700 via-neutral-800 to-neutral-900 ring-1 ring-white/10"
				role="group"
				aria-label={t('tv_admin.wm_preview')}
			>
				<span class="absolute inset-0 flex items-center justify-center text-xs text-neutral-500">{t('tv_admin.wm_programme')}</span>
				{#each WATERMARK_CORNERS as corner (corner)}
					<button
						type="button"
						class="absolute h-1/2 w-1/2 {cornerPlace[corner]} transition-colors hover:bg-white/5 {value.corner === corner ? 'bg-gold/5' : ''}"
						aria-label={t(`tv_admin.wm_corner.${corner}`)}
						aria-pressed={value.corner === corner}
						onclick={() => (value.corner = corner)}
					></button>
				{/each}
				{#if logoSrc}
					<img
						src={logoSrc}
						alt={t('tv_admin.logo_alt')}
						class="pointer-events-none absolute h-auto"
						style:left={box.left}
						style:right={box.right}
						style:top={box.top}
						style:bottom={box.bottom}
						style:width={box.width}
						style:opacity={box.opacity}
					/>
				{:else}
					<span
						class="pointer-events-none absolute rounded border border-dashed border-gold/60 px-1 text-center text-[10px] text-gold/80"
						style:left={box.left}
						style:right={box.right}
						style:top={box.top}
						style:bottom={box.bottom}
						style:width={box.width}
					>{t('tv_admin.wm_no_logo')}</span>
				{/if}
			</div>
			<p class="mt-1 text-xs text-neutral-500">{t('tv_admin.wm_click_corner')}</p>
		</div>
		<div class="flex flex-col gap-3 text-xs text-neutral-400">
			<label class="flex flex-col gap-1">
				{t('tv_admin.wm_size', { value: value.size_pct })}
				<input type="range" min="2" max="40" step="0.5" bind:value={value.size_pct} />
			</label>
			<label class="flex flex-col gap-1">
				{t('tv_admin.wm_opacity', { value: Math.round(value.opacity * 100) })}
				<input type="range" min="0.05" max="1" step="0.05" bind:value={value.opacity} />
			</label>
			<label class="flex flex-col gap-1">
				{t('tv_admin.wm_margin', { value: value.margin_pct })}
				<input type="range" min="0" max="20" step="0.5" bind:value={value.margin_pct} />
			</label>
			<div class="grid grid-cols-3 gap-2">
				<label class="flex flex-col gap-1">
					{t('tv_admin.wm_delay')}
					<input type="number" min="0" max="600" step="1" class={field} bind:value={value.delay_seconds} />
				</label>
				<label class="flex flex-col gap-1">
					{t('tv_admin.wm_hide_end')}
					<input type="number" min="0" max="600" step="1" class={field} bind:value={value.hide_before_end_seconds} />
				</label>
				<label class="flex flex-col gap-1">
					{t('tv_admin.wm_fade')}
					<input type="number" min="0" max="10" step="0.5" class={field} bind:value={value.fade_seconds} />
				</label>
			</div>
		</div>
	</div>
</fieldset>
