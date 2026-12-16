<!--
  Faza 41: "Akceleracja sprzętowa" at the top of "Sprzęt i Transkodowanie".
  What the server found (a short test encode on each candidate): the
  result per encoder, the current choice, whether the server switched it
  on by itself (a fresh installation), one click to switch the suggestion
  on, "Wykryj ponownie", and hints when nothing works (Docker devices,
  drivers). A choice saved by the administrator is never overwritten.
-->
<script lang="ts">
	import Icon from '$lib/components/Icon.svelte';
	import { onMount } from 'svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { api } from '$lib/playback/api';
	import { formatDateTime } from '$lib/stats/format';
	import { showToast } from '$lib/toast/toast.svelte';
	import type { components } from '$lib/api/schema';

	type Status = components['schemas']['AutoStatus'];
	type Test = {
		encoder: string;
		api: string;
		device: string | null;
		ok: boolean;
		error: string | null;
	};

	interface Props {
		/** The settings changed (the forms below reload). */
		onchanged?: () => void;
	}
	let { onchanged }: Props = $props();

	let token = '';
	let status = $state<Status | null>(null);
	let busy = $state(false);

	async function load() {
		try {
			status = await api<Status>(token, '/api/admin/hardware/auto');
		} catch {
			status = null;
		}
	}

	async function detect() {
		busy = true;
		try {
			status = await api<Status>(token, '/api/admin/hardware/auto/detect', 'POST');
		} catch {
			showToast('error', () => t('hw_auto.failed'));
		} finally {
			busy = false;
		}
	}

	async function apply() {
		busy = true;
		try {
			status = await api<Status>(token, '/api/admin/hardware/auto/apply', 'POST');
			showToast('success', () => t('hw_auto.applied_toast'));
			onchanged?.();
		} catch {
			showToast('error', () => t('hw_auto.failed'));
		} finally {
			busy = false;
		}
	}

	onMount(() => {
		token = getSessionCookieClientSide() ?? '';
		void load();
	});

	const tests = $derived((status?.last?.tests ?? []) as Test[]);
	const apiName = (mode: string) => t(`hw_auto.api.${mode}`);
	const autoOn = $derived(
		!!status?.last?.applied && status.last.mode === status.current_mode && !status.manual
	);
	const canApply = $derived(!!status?.suggestion && status.suggestion.mode !== status.current_mode);
</script>

<section class="mb-10 rounded-xl bg-white/[0.04] p-5 ring-1 ring-white/10" data-testid="hw-auto">
	<h2 class="mb-1 flex items-center gap-2 text-2xl">
		<Icon name="monitor" class="size-6 text-gold" />{t('hw_auto.title')}
	</h2>
	<p class="mb-4 text-sm text-neutral-400">{t('hw_auto.hint')}</p>
	{#if status}
		<p class="text-sm" data-testid="hw-auto-current">
			{t('hw_auto.current', {
				mode: status.current_mode === 'none' ? t('hw_auto.cpu') : apiName(status.current_mode)
			})}
		</p>
		{#if autoOn && status.last}
			<p
				class="mt-2 flex items-start gap-2 rounded-lg bg-gold/10 p-3 text-sm text-gold ring-1 ring-gold/30"
				role="status"
				data-testid="hw-auto-applied"
			>
				<Icon name="check" class="mt-0.5 size-4 shrink-0" />{t('hw_auto.applied', {
					mode: apiName(status.last.mode ?? ''),
					encoder: status.last.encoder ?? ''
				})}
			</p>
		{:else if canApply && status.suggestion}
			<p class="mt-2 text-sm text-neutral-200" data-testid="hw-auto-suggestion">
				{t('hw_auto.suggestion', {
					mode: apiName(status.suggestion.mode),
					encoder: status.suggestion.encoder
				})}
			</p>
		{/if}
		{#if status.last}
			<p class="mt-2 text-xs text-neutral-400">
				{t('hw_auto.last_run', { when: formatDateTime(status.last.ran_at) })}
			</p>
			{#if tests.length}
				<ul class="mt-3 flex flex-col gap-1 text-sm" data-testid="hw-auto-tests">
					{#each tests as test, i (i)}
						<li class="flex flex-wrap items-center gap-2">
							<Icon
								name={test.ok ? 'check' : 'close'}
								class="size-4 {test.ok ? 'text-emerald-400' : 'text-red-400'}"
							/>
							<span class="font-mono text-xs">{test.encoder}</span>
							{#if test.device}<span class="text-xs text-neutral-400">{test.device}</span>{/if}
							<span class="text-xs {test.ok ? 'text-emerald-300' : 'text-red-300'}"
								>{test.ok ? t('hw_auto.ok') : (test.error ?? t('hw_auto.error'))}</span
							>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="mt-3 text-sm text-neutral-400">{t('hw_auto.no_tests')}</p>
			{/if}
			{#each status.last.hints as hint (hint)}
				<p
					class="mt-3 flex items-start gap-2 rounded-lg bg-white/5 p-3 text-sm text-neutral-200"
					data-testid="hw-auto-hint"
				>
					<Icon name="info" class="mt-0.5 size-4 shrink-0 text-gold" />{t(`hw_auto.hints.${hint}`)}
				</p>
			{/each}
		{/if}
		<p class="mt-3 text-xs text-neutral-400">{t('hw_auto.cpu_note')}</p>
		<div class="mt-4 flex flex-wrap gap-2">
			{#if canApply}
				<button
					type="button"
					class="inline-flex items-center gap-2 rounded-full bg-gold px-4 py-2 text-sm font-semibold text-black disabled:opacity-50"
					onclick={apply}
					disabled={busy}
					data-testid="hw-auto-apply"
					><Icon name="check" class="size-4" />{t('hw_auto.apply')}</button
				>
			{/if}
			<button
				type="button"
				class="inline-flex items-center gap-2 rounded-full bg-white/10 px-4 py-2 text-sm ring-1 ring-white/15 hover:bg-white/15 disabled:opacity-50"
				onclick={detect}
				disabled={busy}
				data-testid="hw-auto-detect"
				><Icon name="refresh" class="size-4 {busy ? 'animate-spin' : ''}" />{busy
					? t('hw_auto.detecting')
					: t('hw_auto.detect')}</button
			>
		</div>
	{:else}
		<p class="text-sm text-neutral-400">{t('common.loading')}</p>
	{/if}
</section>
