<!--
  Faza 35 — the statistics' filter bar, sticky at the top of the page:
  the range (Today / 7 / 30 / 90 days / a year, or own dates), the
  comparison with the previous period, the grouping of the charts, then
  sources (libraries with their type icon and item count, own TV
  channels), accounts (with avatars), kinds, systems, devices, browsers
  and play methods — every one a multi-select with search. Every
  change goes to the URL (`onchange`), so a view can be linked; "Clear"
  goes back to the defaults. Saved views and the export live here too.
-->
<script lang="ts">
	import { APPS, appIcon, appLabel } from '$lib/devices/labels';
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import MultiPicker, { type PickerOption } from './MultiPicker.svelte';
	import { avatarUrl, type OptionsResponse, type SavedView } from './api';
	import { KIND_ICONS, KINDS, kindColor, libraryLook, METHOD_COLORS } from './colors';
	import { formatNumber } from './format';
	import {
		browserLabel,
		deviceLabel,
		kindLabel,
		libraryTypeLabel,
		methodLabel,
		platformLabel
	} from './labels';
	import {
		DEFAULT_QUERY,
		GRANULARITIES,
		METHODS,
		RANGES,
		isFiltered,
		type StatsQuery
	} from './query';

	let {
		q,
		options,
		token,
		views = [],
		onchange,
		onsaveview,
		onapplyview,
		ondeleteview,
		onexport,
		onsettings
	}: {
		q: StatsQuery;
		options: OptionsResponse | null;
		token: string;
		views?: SavedView[];
		onchange: (next: StatsQuery) => void;
		onsaveview: (name: string) => void;
		onapplyview: (query: string) => void;
		ondeleteview: (id: string) => void;
		onexport: (format: 'csv' | 'json') => void;
		onsettings: () => void;
	} = $props();

	let viewsOpen = $state(false);
	let exportOpen = $state(false);
	let viewName = $state('');
	let custom = $state(false);

	const set = (patch: Partial<StatsQuery>) => onchange({ ...q, ...patch });
	const today = () => new Date().toISOString().slice(0, 10);

	const sourceOptions = $derived<PickerOption[]>([
		...(options?.libraries ?? []).map((l) => {
			const look = libraryLook(l.library_type);
			return {
				value: l.id,
				label: l.name,
				sub: [
					libraryTypeLabel(l.library_type),
					l.subtitle,
					t('analytics.items_count', { count: formatNumber(l.items) })
				]
					.filter(Boolean)
					.join(' · '),
				icon: look.icon,
				color: look.color
			};
		}),
		...(options && options.tv_channels > 0
			? [
					{
						value: 'tv',
						label: t('analytics.own_tv'),
						sub: t('analytics.channels_count', { count: options.tv_channels }),
						icon: 'tv' as const,
						color: kindColor('tv')
					}
				]
			: [])
	]);
	const userOptions = $derived<PickerOption[]>(
		(options?.users ?? []).map((u) => ({
			value: u.id,
			label: u.username,
			sub: u.disabled ? t('analytics.disabled_account') : undefined,
			avatar: { username: u.username, url: avatarUrl(u.id, u.avatar_version, token) }
		}))
	);
	const kindOptions = $derived<PickerOption[]>(
		KINDS.map((k) => ({ value: k, label: kindLabel(k), icon: KIND_ICONS[k], color: kindColor(k) }))
	);
	const platformOptions = $derived<PickerOption[]>(
		(options?.platforms ?? []).map((p) => ({ value: p, label: platformLabel(p) }))
	);
	const deviceOptions = $derived<PickerOption[]>(
		(options?.device_types ?? []).map((p) => ({ value: p, label: deviceLabel(p) }))
	);
	const browserOptions = $derived<PickerOption[]>(
		(options?.browsers ?? []).map((p) => ({ value: p, label: browserLabel(p) }))
	);
	const appOptions = $derived<PickerOption[]>(
		APPS.map((a) => ({ value: a, label: appLabel(a), icon: appIcon(a) }))
	);
	const methodOptions = $derived<PickerOption[]>(
		METHODS.map((m) => ({ value: m, label: methodLabel(m), color: METHOD_COLORS[m] }))
	);
	const showCustom = $derived(custom || q.range === '');

	function chip(active: boolean): string {
		return `rounded-full border px-3 py-1.5 text-sm transition-colors focus-visible:outline-2 focus-visible:outline-gold ${active ? 'border-gold bg-gold/15 text-gold' : 'border-white/15 text-neutral-300 hover:border-gold/60'}`;
	}

	function saveView(event: SubmitEvent) {
		event.preventDefault();
		const name = viewName.trim();
		if (!name) return;
		onsaveview(name);
		viewName = '';
		viewsOpen = false;
	}

	function onwindowclick(event: MouseEvent) {
		const target = event.target as HTMLElement;
		if (!target.closest('[data-menu]')) {
			viewsOpen = false;
			exportOpen = false;
		}
	}
</script>

<svelte:window onclick={onwindowclick} />

<section
	class="filter-bar relative z-30 -mx-4 mb-5 border-b border-white/10 bg-base/90 px-4 py-3 backdrop-blur md:sticky md:top-[4.5rem] md:-mx-8 md:px-8"
	aria-label={t('analytics.filters')}
>
	<div class="flex flex-wrap items-center gap-2">
		{#each RANGES as range (range)}
			<button
				type="button"
				class={chip(q.range === range)}
				aria-pressed={q.range === range}
				onclick={() => ((custom = false), set({ range, from: '', to: '' }))}
				>{t(`analytics.ranges.${range}`)}</button
			>
		{/each}
		<button
			type="button"
			class={chip(showCustom)}
			aria-pressed={q.range === ''}
			onclick={() => (custom = !custom)}
		>
			<Icon name="tune" class="mr-1 inline size-3.5" />{t('analytics.ranges.custom')}
		</button>
		{#if showCustom}
			<span class="flex items-center gap-1.5 text-sm">
				<label class="sr-only" for="stats-from">{t('analytics.from')}</label>
				<input
					id="stats-from"
					type="date"
					max={q.to || today()}
					value={q.from}
					onchange={(e) => {
						const from = (e.currentTarget as HTMLInputElement).value;
						if (from) set({ range: '', from, to: q.to && q.to >= from ? q.to : today() });
					}}
					class="rounded-md border border-white/15 bg-surface px-2 py-1 text-neutral-100 focus:border-gold focus:outline-none"
				/>
				<span aria-hidden="true">–</span>
				<label class="sr-only" for="stats-to">{t('analytics.to')}</label>
				<input
					id="stats-to"
					type="date"
					min={q.from}
					max={today()}
					value={q.to}
					onchange={(e) => {
						const to = (e.currentTarget as HTMLInputElement).value;
						if (to) set({ range: '', to, from: q.from && q.from <= to ? q.from : to });
					}}
					class="rounded-md border border-white/15 bg-surface px-2 py-1 text-neutral-100 focus:border-gold focus:outline-none"
				/>
			</span>
		{/if}
		<label class="ml-1 flex items-center gap-1.5 text-sm text-neutral-300">
			<input
				type="checkbox"
				class="accent-gold"
				checked={q.compare}
				onchange={() => set({ compare: !q.compare })}
			/>
			{t('analytics.compare')}
		</label>
		<label class="flex items-center gap-1.5 text-sm text-neutral-300">
			<span class="text-neutral-400">{t('analytics.grouping')}</span>
			<select
				class="rounded-md border border-white/15 bg-surface py-1 pr-8 pl-2 text-neutral-100 focus:border-gold focus:outline-none"
				value={q.granularity}
				onchange={(e) =>
					set({
						granularity: (e.currentTarget as HTMLSelectElement).value as StatsQuery['granularity']
					})}
			>
				<option value="">{t('analytics.granularity.auto')}</option>
				{#each GRANULARITIES as g (g)}<option value={g}>{t(`analytics.granularity.${g}`)}</option
					>{/each}
			</select>
		</label>

		<div class="no-print ml-auto flex items-center gap-1">
			{#if isFiltered(q) || q.range !== DEFAULT_QUERY.range}
				<button
					type="button"
					class="rounded-md px-2.5 py-1.5 text-sm text-neutral-400 hover:text-gold focus-visible:outline-2 focus-visible:outline-gold"
					onclick={() => onchange({ ...DEFAULT_QUERY })}
				>
					{t('analytics.clear_filters')}
				</button>
			{/if}
			<div class="relative" data-menu>
				<button
					type="button"
					class="flex items-center gap-1.5 rounded-md border border-white/15 px-2.5 py-1.5 text-sm text-neutral-200 hover:border-gold focus-visible:outline-2 focus-visible:outline-gold"
					aria-expanded={viewsOpen}
					onclick={() => ((viewsOpen = !viewsOpen), (exportOpen = false))}
				>
					<Icon name="bookmark" class="size-4" />{t('analytics.views')}
				</button>
				{#if viewsOpen}
					<div
						class="absolute right-0 z-40 mt-1 w-72 rounded-lg bg-neutral-900 p-2 shadow-2xl ring-1 ring-white/15"
					>
						<ul class="max-h-60 overflow-y-auto">
							{#each views as view (view.id)}
								<li class="flex items-center gap-1">
									<button
										type="button"
										class="min-w-0 flex-1 truncate rounded px-2 py-1.5 text-left text-sm hover:bg-white/5"
										onclick={() => ((viewsOpen = false), onapplyview(view.query))}
										>{view.name}</button
									>
									<button
										type="button"
										class="grid size-7 place-items-center rounded text-neutral-500 hover:text-red-300"
										aria-label={t('analytics.delete_view', { name: view.name })}
										onclick={() => ondeleteview(view.id)}
									>
										<Icon name="trash" class="size-3.5" />
									</button>
								</li>
							{:else}
								<li class="px-2 py-2 text-xs text-neutral-500">{t('analytics.no_views')}</li>
							{/each}
						</ul>
						<form class="mt-2 flex gap-1 border-t border-white/10 pt-2" onsubmit={saveView}>
							<label class="sr-only" for="stats-view-name">{t('analytics.view_name')}</label>
							<input
								id="stats-view-name"
								bind:value={viewName}
								maxlength="80"
								placeholder={t('analytics.view_name')}
								class="min-w-0 flex-1 rounded-md border border-white/15 bg-black px-2 py-1 text-sm focus:border-gold focus:outline-none"
							/>
							<button
								type="submit"
								class="rounded-md bg-gold px-2.5 py-1 text-sm font-medium text-black hover:bg-gold-dim disabled:opacity-50"
								disabled={!viewName.trim()}>{t('analytics.save_view')}</button
							>
						</form>
					</div>
				{/if}
			</div>
			<div class="relative" data-menu>
				<button
					type="button"
					class="flex items-center gap-1.5 rounded-md border border-white/15 px-2.5 py-1.5 text-sm text-neutral-200 hover:border-gold focus-visible:outline-2 focus-visible:outline-gold"
					aria-expanded={exportOpen}
					onclick={() => ((exportOpen = !exportOpen), (viewsOpen = false))}
				>
					<Icon name="download" class="size-4" />{t('analytics.export')}
				</button>
				{#if exportOpen}
					<ul
						class="absolute right-0 z-40 mt-1 w-56 rounded-lg bg-neutral-900 p-1 text-sm shadow-2xl ring-1 ring-white/15"
					>
						<li>
							<button
								type="button"
								class="w-full rounded px-3 py-2 text-left hover:bg-white/5"
								onclick={() => ((exportOpen = false), onexport('csv'))}
								>{t('analytics.export_csv')}</button
							>
						</li>
						<li>
							<button
								type="button"
								class="w-full rounded px-3 py-2 text-left hover:bg-white/5"
								onclick={() => ((exportOpen = false), onexport('json'))}
								>{t('analytics.export_json')}</button
							>
						</li>
						<li>
							<button
								type="button"
								class="w-full rounded px-3 py-2 text-left hover:bg-white/5"
								onclick={() => ((exportOpen = false), window.print())}
								>{t('analytics.print')}</button
							>
						</li>
					</ul>
				{/if}
			</div>
			<button
				type="button"
				class="grid size-8 place-items-center rounded-md border border-white/15 text-neutral-300 hover:border-gold hover:text-gold focus-visible:outline-2 focus-visible:outline-gold"
				aria-label={t('analytics.settings')}
				title={t('analytics.settings')}
				onclick={onsettings}
			>
				<Icon name="settings" class="size-4" />
			</button>
		</div>
	</div>

	<div class="mt-3 grid grid-cols-2 gap-2 md:grid-cols-4 xl:grid-cols-7">
		<MultiPicker
			label={t('analytics.pick.sources')}
			allLabel={t('analytics.pick.all_sources')}
			icon="stack"
			options={sourceOptions}
			selected={q.sources}
			onchange={(sources) => set({ sources })}
		/>
		<MultiPicker
			label={t('analytics.pick.users')}
			allLabel={t('analytics.pick.all_users')}
			icon="users"
			options={userOptions}
			selected={q.users}
			onchange={(users) => set({ users })}
		/>
		<MultiPicker
			label={t('analytics.pick.kinds')}
			allLabel={t('analytics.pick.all_kinds')}
			icon="film"
			options={kindOptions}
			selected={q.kinds}
			searchable={false}
			onchange={(kinds) => set({ kinds })}
		/>
		<MultiPicker
			label={t('analytics_apps.pick_apps')}
			allLabel={t('analytics_apps.all_apps')}
			icon="smartphone"
			options={appOptions}
			selected={q.apps}
			searchable={false}
			onchange={(apps) => set({ apps })}
		/>
		<MultiPicker
			label={t('analytics.pick.platforms')}
			allLabel={t('analytics.pick.all_platforms')}
			icon="globe"
			options={platformOptions}
			selected={q.platforms}
			searchable={false}
			onchange={(platforms) => set({ platforms })}
		/>
		<MultiPicker
			label={t('analytics.pick.devices')}
			allLabel={t('analytics.pick.all_devices')}
			icon="tv"
			options={deviceOptions}
			selected={q.devices}
			searchable={false}
			onchange={(devices) => set({ devices })}
		/>
		<MultiPicker
			label={t('analytics.pick.browsers')}
			allLabel={t('analytics.pick.all_browsers')}
			icon="globe"
			options={browserOptions}
			selected={q.browsers}
			searchable={false}
			onchange={(browsers) => set({ browsers })}
		/>
		<MultiPicker
			label={t('analytics.pick.methods')}
			allLabel={t('analytics.pick.all_methods')}
			icon="play"
			options={methodOptions}
			selected={q.methods}
			searchable={false}
			onchange={(methods) => set({ methods })}
		/>
	</div>
</section>
