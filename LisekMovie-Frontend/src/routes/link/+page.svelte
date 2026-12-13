<!--
  Faza 37 — "Połącz urządzenie": approving a device code (RFC 8628). A TV
  or an app shows `ABCD-EFGH` and a QR code of `/link?code=ABCD-EFGH`; the
  person, signed in here, checks the code, sees which app and device asks
  ("LisekMovie Android TV · Salon", when and from where) and approves or
  declines. Wrong and expired codes say so; too many wrong codes wait.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import Icon from '$lib/components/Icon.svelte';
	import { formatDateTime } from '$lib/stats/format';
	import { decideCode, lookupCode, DevicesError, type DeviceCodeInfo } from '$lib/devices/api';
	import { appIcon, clientName, placeLabel, platformName } from '$lib/devices/labels';
	import { normalizeCode, formatCode } from '$lib/devices/code';

	const token = $derived(getSessionCookieClientSide() ?? '');
	const user = $derived(page.data.user);

	let typed = $state('');
	let info = $state<DeviceCodeInfo | null>(null);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let done = $state<'approved' | 'denied' | null>(null);

	function message(e: unknown): string {
		if (!(e instanceof DevicesError)) return t('link.errors.default');
		if (e.code === 'too_many_attempts' || e.status === 429) {
			return t('link.errors.too_many_attempts', { minutes: Math.max(1, Math.ceil((e.retryAfter ?? 900) / 60)) });
		}
		if (e.code === 'invalid_code' || e.status === 404) return t('link.errors.invalid_code');
		if (e.code === 'network_error') return t('link.errors.network_error');
		return t('link.errors.default');
	}

	async function check(event?: SubmitEvent) {
		event?.preventDefault();
		const code = normalizeCode(typed);
		if (!code) {
			error = t('link.errors.invalid_code');
			return;
		}
		busy = true;
		error = null;
		try {
			info = await lookupCode(token, formatCode(code));
		} catch (e) {
			info = null;
			error = message(e);
		} finally {
			busy = false;
		}
	}

	async function decide(approve: boolean) {
		if (!info) return;
		busy = true;
		error = null;
		try {
			await decideCode(token, info.user_code, approve);
			done = approve ? 'approved' : 'denied';
		} catch (e) {
			error = message(e);
			info = null;
		} finally {
			busy = false;
		}
	}

	function reset() {
		typed = '';
		info = null;
		done = null;
		error = null;
	}

	onMount(() => {
		const fromLink = page.url.searchParams.get('code');
		if (fromLink) {
			typed = fromLink;
			void check();
		}
	});
</script>

<main class="mx-auto flex min-h-[70dvh] w-full max-w-lg flex-col justify-center px-4 pt-24 pb-12">
	<div class="rounded-2xl border border-white/10 bg-white/[0.03] p-6 sm:p-8">
		<h1 class="flex items-center gap-2 text-2xl font-semibold">
			<Icon name="tv" class="size-6 text-gold" />
			{t('link.title')}
		</h1>

		{#if done}
			<div class="mt-6 flex items-start gap-3 rounded-lg p-4 {done === 'approved' ? 'bg-emerald-500/10 text-emerald-100' : 'bg-white/5 text-neutral-200'}" role="status">
				<Icon name={done === 'approved' ? 'check' : 'close'} class="mt-0.5 size-5 shrink-0" />
				<p>{done === 'approved' ? t('link.approved') : t('link.denied')}</p>
			</div>
			<button type="button" class="btn mt-6" onclick={reset}>{t('link.another')}</button>
		{:else if info}
			<h2 class="mt-6 text-lg font-medium">{t('link.question')}</h2>
			<div class="mt-4 flex items-start gap-3 rounded-xl border border-gold/30 bg-gold/[0.06] p-4">
				<span class="flex size-11 shrink-0 items-center justify-center rounded-lg bg-white/10 text-gold">
					<Icon name={appIcon(info.app)} class="size-6" />
				</span>
				<div class="min-w-0">
					<p class="font-medium text-white">
						{t('link.confirm_text', {
							user: user?.username ?? '',
							client: clientName(info.app, info.platform)
						})}
					</p>
					{#if info.device_name}
						<p class="mt-1 text-sm text-neutral-300">
							{t('link.device_line', { platform: platformName(info.platform), device: info.device_name })}
						</p>
					{/if}
					<p class="mt-1 text-xs text-neutral-400">
						{t('link.asked', { when: formatDateTime(info.created_at), place: placeLabel(info.ip, null) })}
					</p>
					<p class="mt-2 font-mono text-sm tracking-widest text-gold">{info.user_code}</p>
				</div>
			</div>
			<p class="mt-4 text-xs text-neutral-400">{t('link.warning')}</p>
			<div class="mt-6 flex flex-wrap gap-3">
				<button type="button" class="btn primary" disabled={busy} onclick={() => decide(true)}>
					<Icon name="check" class="size-4" />{t('link.approve')}
				</button>
				<button type="button" class="btn" disabled={busy} onclick={() => decide(false)}>
					<Icon name="close" class="size-4" />{t('link.deny')}
				</button>
			</div>
		{:else}
			<p class="mt-2 text-sm text-neutral-400">{t('link.hint')}</p>
			<form class="mt-6 flex flex-col gap-3" onsubmit={check}>
				<label class="flex flex-col gap-1 text-sm text-neutral-300">
					{t('link.code_label')}
					<input
						class="rounded-md border border-neutral-700 bg-black px-3 py-3 text-center font-mono text-2xl tracking-[0.3em] text-white uppercase focus:border-gold"
						bind:value={typed}
						maxlength="12"
						autocomplete="one-time-code"
						autocapitalize="characters"
						spellcheck="false"
						placeholder={t('link.placeholder')}
						aria-invalid={error ? 'true' : undefined}
					/>
				</label>
				<button type="submit" class="btn primary justify-center" disabled={busy || typed.trim().length < 8}>
					{busy ? t('link.checking') : t('link.check')}
				</button>
			</form>
		{/if}

		{#if error}
			<p class="mt-4 text-sm text-red-300" role="alert">{error}</p>
		{/if}
	</div>
</main>

<style>
	.btn {
		display: inline-flex;
		align-items: center;
		gap: 0.45rem;
		border: 1px solid #525252;
		border-radius: 0.5rem;
		padding: 0.6rem 1rem;
		font-size: 0.9rem;
		font-weight: 500;
	}
	.btn:disabled {
		cursor: not-allowed;
		opacity: 0.5;
	}
	.btn.primary {
		border-color: var(--color-gold);
		background: var(--color-gold);
		color: #111;
	}
	.btn:focus-visible,
	input:focus-visible {
		outline: 2px solid var(--color-gold);
		outline-offset: 2px;
	}
</style>
