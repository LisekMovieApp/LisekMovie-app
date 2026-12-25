<!--
  Admin Panel — Notifications. Faza 52: targets (Discord, Telegram, any
  webhook, ntfy, Gotify, Slack) with what each of them gets and how it is
  doing, the log of deliveries, and how changes become events. Replaces the
  webhooks of Faza 10 (moved to targets when the server starts).
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { getLocale, t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import ScrollTabs from '$lib/components/ScrollTabs.svelte';
	import { fetchLibraries, type Library } from '$lib/admin/libraries';
	import DeliveryLog from '$lib/admin/notify/DeliveryLog.svelte';
	import EventSettings from '$lib/admin/notify/EventSettings.svelte';
	import TargetForm from '$lib/admin/notify/TargetForm.svelte';
	import {
		NotifyError,
		clockOf,
		deleteTarget,
		fetchSettings,
		fetchTargets,
		resumeTarget,
		testTarget,
		type IntegrationSettings,
		type SavedTarget,
		type Target
	} from '$lib/admin/notify/api';

	const TABS = ['targets', 'log', 'settings'] as const;
	let tab = $state<(typeof TABS)[number]>('targets');
	let targets = $state<Target[]>([]);
	let libraries = $state<Library[]>([]);
	let settings = $state<IntegrationSettings | null>(null);
	let loading = $state(true);
	let failed = $state(false);
	let editing = $state<Target | 'new' | null>(null);
	let busy = $state<string | null>(null);
	let confirming = $state<string | null>(null);
	let results = $state<Record<string, { ok: boolean; text: string }>>({});
	/** A webhook's signing key, shown until the page is left. */
	let signing = $state<{ name: string; key: string } | null>(null);
	let copied = $state(false);

	const token = () => getSessionCookieClientSide() ?? '';

	async function load() {
		failed = false;
		try {
			[targets, settings] = await Promise.all([fetchTargets(token()), fetchSettings(token())]);
		} catch {
			failed = true;
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		void load();
		fetchLibraries(token())
			.then((list) => (libraries = list))
			.catch(() => {});
	});

	function saved(answer: SavedTarget) {
		editing = null;
		if (answer.signing_key) {
			signing = { name: answer.target.name, key: answer.signing_key };
			copied = false;
		}
		void load();
	}

	async function act(target: Target, what: 'test' | 'resume' | 'delete') {
		if (what === 'delete' && confirming !== target.id) {
			confirming = target.id;
			return;
		}
		confirming = null;
		busy = target.id;
		try {
			if (what === 'test') {
				const r = await testTarget(token(), target.id);
				const known = ['timeout', 'blocked_address', 'connection_failed', 'invalid_url'];
				const why = r.error && known.includes(r.error) ? t(`notify.reason.${r.error}`) : (r.error ?? '');
				results[target.id] = { ok: r.ok, text: r.ok ? t('notify.test_ok', { ms: r.duration_ms }) : t('notify.test_failed', { reason: why }) };
			} else if (what === 'resume') await resumeTarget(token(), target.id);
			else await deleteTarget(token(), target.id);
			await load();
		} catch (e) {
			results[target.id] = { ok: false, text: (e instanceof NotifyError && e.text(getLocale())) || t('notify.failed') };
		} finally {
			busy = null;
		}
	}

	async function copyKey() {
		try {
			await navigator.clipboard.writeText(signing?.key ?? '');
			copied = true;
		} catch {
			copied = false;
		}
	}

	const when = (iso: string) => new Date(iso).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
	const button = 'rounded-md border border-neutral-700 px-3 py-1.5 text-sm whitespace-nowrap text-neutral-200 transition-colors hover:border-gold-dim disabled:opacity-50';
</script>

<main class="min-h-screen bg-base px-4 py-12 md:px-8">
	<div class="mx-auto max-w-5xl">
		<div class="flex flex-wrap items-start justify-between gap-3">
			<div class="min-w-0 flex-1">
				<h1 class="flex items-center gap-2 text-2xl font-semibold text-neutral-100"><Icon name="bell" class="size-6 shrink-0 text-gold" />{t('notify.title')}</h1>
				<p class="mt-1 text-sm text-neutral-400">{t('notify.subtitle')}</p>
			</div>
			<button type="button" class="flex items-center gap-1.5 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black transition-colors hover:bg-gold-dim" onclick={() => (editing = 'new')}
				><Icon name="plus" class="size-4" />{t('notify.add')}</button
			>
		</div>
		<p class="mt-3 text-sm text-neutral-400"><a href={resolve('/admin/api')} class="text-gold hover:underline">{t('notify.to_api')}</a></p>

		{#if signing}
			<section class="mt-4 rounded-lg bg-black/40 p-4 ring-1 ring-gold/40" aria-labelledby="signing-title">
				<h2 id="signing-title" class="text-sm font-semibold text-gold">{t('notify.signing_title', { name: signing.name })}</h2>
				<p class="mt-1 text-xs text-neutral-400">{t('notify.signing_hint')}</p>
				<div class="mt-3 flex flex-wrap items-center gap-2">
					<code class="min-w-0 flex-1 rounded bg-white/5 px-2 py-1.5 text-xs break-all" data-testid="signing-key">{signing.key}</code>
					<button type="button" class={button} onclick={copyKey}>{copied ? t('api_keys.copied') : t('api_keys.copy')}</button>
				</div>
			</section>
		{/if}

		<div class="mt-6 border-b border-white/10">
			<ScrollTabs class="gap-1 text-sm" current={tab}>
				{#each TABS as name (name)}
					<button
						type="button"
						aria-current={tab === name ? 'page' : undefined}
						class="border-b-2 px-3 py-2 whitespace-nowrap {tab === name ? 'border-gold text-gold' : 'border-transparent text-neutral-300 hover:text-neutral-100'}"
						onclick={() => (tab = name)}>{t(`notify.tab.${name}`)}</button
					>
				{/each}
			</ScrollTabs>
		</div>

		<div class="mt-6">
			{#if loading}
				<p class="text-sm text-neutral-400">{t('admin.loading')}</p>
			{:else if failed}
				<p role="alert" class="text-sm text-red-400">{t('admin.load_failed')} <button type="button" class="text-gold underline" onclick={load}>{t('notify.log.refresh')}</button></p>
			{:else if tab === 'targets'}
				{#if targets.length === 0}<p class="text-sm text-neutral-400">{t('notify.none')}</p>{/if}
				<ul class="flex flex-col gap-3">
					{#each targets as target (target.id)}
						<li class="rounded-lg border border-white/10 bg-surface/60 p-4" data-testid="target">
							<div class="flex flex-wrap items-start justify-between gap-3">
								<div class="min-w-0 flex-1 basis-60">
									<h2 class="flex flex-wrap items-center gap-2 font-medium text-neutral-100">
										{target.name}
										<span class="rounded bg-white/10 px-1.5 py-0.5 text-xs font-normal text-neutral-300">{t(`notify.service.${target.service}`)}</span>
										{#if !target.enabled}<span class="rounded bg-white/10 px-1.5 py-0.5 text-xs font-normal text-neutral-400">{t('notify.off')}</span>{/if}
										{#if target.enabled && target.paused_at}<span class="rounded bg-red-400/15 px-1.5 py-0.5 text-xs font-normal text-red-300">{t('notify.paused')}</span>{/if}
									</h2>
									<p class="mt-0.5 font-mono text-xs break-all text-neutral-500">{target.address}</p>
									<p class="mt-2 text-xs text-neutral-400">{target.events.map((e) => t(`notify.event.${e}`)).join(', ')}</p>
									<p class="mt-1 text-xs text-neutral-500">
										{target.digest_minute === null ? t('notify.sends_live') : t('notify.sends_daily', { time: clockOf(target.digest_minute) })}{target.last_ok_at ? ` · ${t('notify.last_ok', { date: when(target.last_ok_at) })}` : ''}
									</p>
									{#if target.last_error}<p class="mt-1 text-xs break-words text-red-300">{t('notify.last_error', { reason: target.last_error })}</p>{/if}
									{#if results[target.id]}<p role="status" class="mt-2 text-sm break-words {results[target.id].ok ? 'text-emerald-300' : 'text-red-300'}">{results[target.id].text}</p>{/if}
								</div>
								<div class="flex flex-wrap gap-2">
									{#if target.enabled && target.paused_at}<button type="button" class={button} disabled={busy !== null} onclick={() => act(target, 'resume')}>{t('notify.resume')}</button>{/if}
									<button type="button" class={button} disabled={busy !== null} onclick={() => act(target, 'test')}>{busy === target.id ? t('notify.sending') : t('notify.test')}</button>
									<button type="button" class={button} disabled={busy !== null} onclick={() => (editing = target)}>{t('api_keys.edit')}</button>
									<button
										type="button"
										disabled={busy !== null}
										onclick={() => act(target, 'delete')}
										class="rounded-md border px-3 py-1.5 text-sm whitespace-nowrap transition-colors disabled:opacity-50 {confirming === target.id ? 'border-red-400 bg-red-400/10 text-red-300' : 'border-neutral-700 text-neutral-200 hover:border-red-400 hover:text-red-300'}"
										>{confirming === target.id ? t('notify.confirm_remove') : t('notify.remove')}</button
									>
								</div>
							</div>
						</li>
					{/each}
				</ul>
				<p class="mt-6 text-xs text-neutral-500">{t('notify.privacy')}</p>
			{:else if tab === 'log'}
				<DeliveryLog token={token()} {targets} />
			{:else if settings}
				<EventSettings token={token()} {settings} onsaved={(s) => (settings = s)} />
			{/if}
		</div>
	</div>
</main>

{#if editing}
	<TargetForm token={token()} {libraries} existing={editing === 'new' ? null : editing} publicUrl={settings?.messages.public_url ?? null} onclose={() => (editing = null)} onsaved={saved} />
{/if}
