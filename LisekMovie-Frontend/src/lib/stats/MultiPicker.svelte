<!--
  Faza 35 — a multi-select in a popover: a search field (case and Polish
  letters do not matter), "All" and the options with checkboxes, each
  with an icon or an avatar and a second line (library type and count).
  The button shows how many are chosen. Esc and a click outside close it.
-->
<script lang="ts" module>
	import type { IconName } from '$lib/components/Icon.svelte';

	export interface PickerOption {
		value: string;
		label: string;
		sub?: string;
		icon?: IconName;
		color?: string;
		/** An account: its avatar (or initial). */
		avatar?: { username: string; url: string | null };
	}
</script>

<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import Avatar from '$lib/components/Avatar.svelte';
	import { matches, toggle } from './query';

	let {
		label,
		options,
		selected = $bindable([]),
		allLabel,
		searchable = true,
		icon = 'stack',
		onchange
	}: {
		label: string;
		options: PickerOption[];
		selected: string[];
		allLabel: string;
		searchable?: boolean;
		icon?: IconName;
		onchange?: (selected: string[]) => void;
	} = $props();

	let open = $state(false);
	let search = $state('');
	let root = $state<HTMLElement>();
	const id = `picker-${Math.random().toString(36).slice(2, 8)}`;
	const visible = $derived(options.filter((o) => matches(`${o.label} ${o.sub ?? ''}`, search)));
	const summary = $derived(
		selected.length === 0
			? allLabel
			: selected.length === 1
				? (options.find((o) => o.value === selected[0])?.label ?? allLabel)
				: t('analytics.selected_count', { count: selected.length })
	);

	function set(next: string[]) {
		selected = next;
		onchange?.(next);
	}

	function onwindowclick(event: MouseEvent) {
		if (open && root && !root.contains(event.target as Node)) open = false;
	}
	function onkeydown(event: KeyboardEvent) {
		if (event.key === 'Escape' && open) {
			event.stopPropagation();
			open = false;
		}
	}
</script>

<svelte:window onclick={onwindowclick} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="relative" bind:this={root} {onkeydown}>
	<button
		type="button"
		class="flex w-full min-w-0 items-center gap-2 rounded-md border px-2.5 py-2 text-left text-sm transition-colors focus-visible:outline-2 focus-visible:outline-gold {selected.length
			? 'border-gold/60 bg-gold/10 text-gold'
			: 'border-white/15 bg-surface text-neutral-200 hover:border-white/30'}"
		aria-haspopup="true"
		aria-expanded={open}
		aria-controls={id}
		onclick={() => (open = !open)}
	>
		<Icon name={icon} class="size-4 shrink-0 opacity-80" />
		<span class="min-w-0 flex-1 truncate"><span class="sr-only">{label}: </span>{summary}</span>
		<Icon name="chevron_right" class="size-3.5 shrink-0 rotate-90 opacity-70" />
	</button>
	{#if open}
		<div
			{id}
			class="absolute left-0 z-40 mt-1 w-[min(22rem,88vw)] rounded-lg bg-neutral-900 p-2 shadow-2xl ring-1 ring-white/15"
			role="group"
			aria-label={label}
		>
			{#if searchable}
				<input
					type="search"
					bind:value={search}
					placeholder={t('analytics.search')}
					aria-label={t('analytics.search_in', { label })}
					class="mb-2 w-full rounded-md border border-white/15 bg-black px-2.5 py-1.5 text-sm text-neutral-100 focus:border-gold focus:outline-none"
				/>
			{/if}
			<ul class="max-h-72 overflow-y-auto overscroll-contain">
				<li>
					<label
						class="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-sm hover:bg-white/5"
					>
						<input
							type="checkbox"
							class="accent-gold"
							checked={selected.length === 0}
							onchange={() => set([])}
						/>
						<span class="font-medium">{allLabel}</span>
					</label>
				</li>
				{#each visible as option (option.value)}
					<li>
						<label
							class="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-sm hover:bg-white/5"
						>
							<input
								type="checkbox"
								class="accent-gold"
								checked={selected.includes(option.value)}
								onchange={() => set(toggle(selected, option.value))}
							/>
							{#if option.avatar}
								<Avatar
									username={option.avatar.username}
									url={option.avatar.url}
									class="size-6 text-xs"
								/>
							{:else if option.icon}
								<span
									class="grid size-6 shrink-0 place-items-center rounded"
									style:background="{option.color ?? '#888'}26"
									style:color={option.color}
								>
									<Icon name={option.icon} class="size-3.5" />
								</span>
							{/if}
							<span class="min-w-0 flex-1">
								<span class="block truncate text-neutral-100">{option.label}</span>
								{#if option.sub}<span class="block truncate text-xs text-neutral-500"
										>{option.sub}</span
									>{/if}
							</span>
						</label>
					</li>
				{:else}
					<li class="px-2 py-3 text-sm text-neutral-500">{t('analytics.no_matches')}</li>
				{/each}
			</ul>
		</div>
	{/if}
</div>
