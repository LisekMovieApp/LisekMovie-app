<!--
  Faza 33 — filler rules by programme kind: for "before the item" (and the
  other positions) a set for films, another for episodes, for concerts or
  for everything, each with "every N-th", a chance, hours and weekdays.
  For a kind, its own rule wins over "everything" and over the plain field
  above; a kind without any rule gets nothing.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { WEEKDAYS, type FillerPreset } from './api';
	import { CONTENT_KINDS, newRule, presetColor, presetsFor, textOn, type AppliesTo, type FillerPosition, type FillerRule } from './sets';

	let {
		rules,
		presets,
		positions,
		onchange
	}: {
		rules: FillerRule[];
		presets: FillerPreset[];
		positions: readonly FillerPosition[];
		onchange: (next: FillerRule[]) => void;
	} = $props();

	function patch(i: number, change: Partial<FillerRule>) {
		onchange(rules.map((r, n) => (n === i ? { ...r, ...change } : r)));
	}
	function remove(i: number) {
		onchange(rules.filter((_, n) => n !== i));
	}
	function add() {
		const position = positions[0];
		const used = new Set(rules.filter((r) => r.position === position).map((r) => r.applies_to ?? 'all'));
		const kind = (['movie', 'episode', 'concert', 'all'] as AppliesTo[]).find((k) => !used.has(k)) ?? 'all';
		onchange([...rules, newRule(position, kind)]);
	}
	const time = (v: string | null | undefined) => (v ? v.slice(0, 5) : '');
	const hhmm = (v: string) => (v ? `${v}:00` : null);
	const kindColor = (k: string) => ({ movie: '#2563EB', episode: '#DC2626', concert: '#7C3AED' })[k] ?? '#525252';
	const field = 'rounded-md border border-neutral-700 bg-black px-2 py-1.5 text-xs text-neutral-100 focus:border-gold';
	const RULE_EDGE = '3px';
</script>

<div class="flex flex-col gap-2" data-testid="rules-editor">
	<div class="flex flex-wrap items-center justify-between gap-2">
		<p class="text-xs font-medium text-neutral-300">{t('tv_admin.rules.title')}</p>
		<button type="button" class="text-xs text-gold hover:underline" onclick={add}>{t('tv_admin.rules.add')}</button>
	</div>
	<p class="text-[11px] text-neutral-500">{t('tv_admin.rules.hint')}</p>
	{#each rules as rule, i (rule.id)}
		{@const kind = rule.applies_to ?? 'all'}
		{@const set = presets.find((p) => p.id === rule.preset)}
		<div class="grid gap-2 rounded-md border border-white/10 p-2 sm:grid-cols-6" style:border-left-color={set ? presetColor(set) : 'transparent'} style:border-left-width={RULE_EDGE} data-testid="rule">
			<label class="flex flex-col gap-1 text-[11px] text-neutral-400">
				{t('tv_admin.rules.position')}
				<select class={field} value={rule.position} onchange={(e) => patch(i, { position: e.currentTarget.value as FillerPosition })}>
					{#each positions as p (p)}<option value={p}>{t(`tv_admin.rules.positions.${p}`)}</option>{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1 text-[11px] text-neutral-400">
				<span class="flex items-center gap-1">{t('tv_admin.rules.applies_to')}<span class="rounded px-1 text-[10px] font-semibold" style:background-color={kindColor(kind)} style:color={textOn(kindColor(kind))}>{t(`tv_admin.sets.for.${kind}`)}</span></span>
				<select class={field} value={kind} onchange={(e) => patch(i, { applies_to: e.currentTarget.value as AppliesTo })}>
					{#each CONTENT_KINDS as k (k)}<option value={k}>{t(`tv_admin.sets.for.${k}`)}</option>{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1 text-[11px] text-neutral-400 sm:col-span-2">
				{t('tv_admin.rules.set')}
				<select class={field} value={rule.preset ?? ''} onchange={(e) => patch(i, { preset: e.currentTarget.value || null })}>
					<option value="">{t('tv_admin.rules.nothing')}</option>
					{#each presetsFor(presets, rule.position === 'tail' ? 'tail' : rule.position === 'mid' ? 'mid' : rule.position === 'post' ? 'post' : 'pre') as p (p.id)}
						<option value={p.id}>{p.icon ? `${p.icon} ` : ''}{p.name} · {t(`tv_admin.sets.for.${p.content_kind ?? 'all'}`)}</option>
					{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1 text-[11px] text-neutral-400">
				{t('tv_admin.rules.every')}
				<input type="number" min="1" max="20" class={field} value={rule.every ?? 1} onchange={(e) => patch(i, { every: Math.min(20, Math.max(1, Math.round(Number(e.currentTarget.value)) || 1)) })} />
			</label>
			<label class="flex flex-col gap-1 text-[11px] text-neutral-400">
				{t('tv_admin.rules.chance')}
				<input type="number" min="1" max="100" class={field} value={rule.chance ?? 100} onchange={(e) => patch(i, { chance: Math.min(100, Math.max(1, Math.round(Number(e.currentTarget.value)) || 100)) })} />
			</label>
			<div class="flex flex-wrap items-end gap-2 sm:col-span-6">
				<label class="flex flex-col gap-1 text-[11px] text-neutral-400">{t('tv_admin.rules.from')}<input type="time" class={field} value={time(rule.from)} onchange={(e) => patch(i, { from: hhmm(e.currentTarget.value) })} /></label>
				<label class="flex flex-col gap-1 text-[11px] text-neutral-400">{t('tv_admin.rules.to')}<input type="time" class={field} value={time(rule.to)} onchange={(e) => patch(i, { to: hhmm(e.currentTarget.value) })} /></label>
				<div class="flex gap-1" role="group" aria-label={t('tv_admin.rules.days')}>
					{#each WEEKDAYS as wd, bit (wd)}
						{@const on = ((rule.days ?? 127) & (1 << bit)) !== 0}
						<button type="button" aria-pressed={on} class="rounded px-1.5 py-0.5 text-[11px] {on ? 'bg-gold/20 text-gold' : 'bg-white/5 text-neutral-500'}" onclick={() => patch(i, { days: ((rule.days ?? 127) ^ (1 << bit)) || 127 })}>{t(`tv_admin.day.${wd}`)}</button>
					{/each}
				</div>
				<button type="button" class="ml-auto text-xs text-red-300 hover:underline" onclick={() => remove(i)}>{t('tv_admin.rules.remove')}</button>
			</div>
		</div>
	{:else}
		<p class="text-[11px] text-neutral-500">{t('tv_admin.rules.none')}</p>
	{/each}
</div>
