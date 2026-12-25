<!--
  Admin Panel — API tab (Faza 25): named keys for scripts and automations
  (Discord / Telegram bots, Home Assistant, own dashboards). A new key is
  shown once, with a ready `curl` line; the list shows each key's name,
  prefix, creation date and when it was last used (updated by the server
  at most once a minute), so unused keys are easy to spot and revoke.
  Keys replace the single bots' key that used to live under Statistics;
  that key kept working and appears here as "Statystyki (bot)".

  Faza 52: scopes of the bot API with presets, limits per key, requests
  counted per key, and changing the rights of a key without a new one.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import {
		API_KEY_HEADER,
		KEY_SCOPES,
		SCOPE_ENDPOINTS,
		curlExample,
		deleteApiKey,
		expired,
		fetchApiKeys,
		type ApiKey,
		type NewApiKey
	} from '$lib/admin/apiKeys';
	import { fetchLibraries, type Library } from '$lib/admin/libraries';
	import { libraryLabel } from '$lib/libraries/types';
	import KeyForm from '$lib/admin/api-keys/KeyForm.svelte';
	import KeyUsage from '$lib/admin/api-keys/KeyUsage.svelte';
	import Icon from '$lib/components/Icon.svelte';

	let keys = $state<ApiKey[]>([]);
	let libraries = $state<Library[]>([]);
	let loading = $state(true);
	let loadFailed = $state(false);
	let errorKey = $state<string | null>(null);
	let fresh = $state<NewApiKey | null>(null);
	let copied = $state<'key' | 'curl' | null>(null);
	let confirmingId = $state<string | null>(null);
	let busyId = $state<string | null>(null);
	let openId = $state<string | null>(null);
	/** The key being changed, `'new'` for a new one. */
	let editing = $state<ApiKey | 'new' | null>(null);

	const origin = typeof location === 'undefined' ? '' : location.origin;
	const example = $derived(fresh ? curlExample(origin, fresh.key, fresh.scopes) : null);

	function token(): string {
		return getSessionCookieClientSide() ?? '';
	}

	async function load() {
		loadFailed = false;
		try {
			keys = await fetchApiKeys(token());
		} catch {
			loadFailed = true;
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		void load();
		// Names for the limits; the page works without them.
		fetchLibraries(token())
			.then((list) => (libraries = list))
			.catch(() => {});
	});

	function created(key: NewApiKey) {
		fresh = key;
		copied = null;
		editing = null;
		void load();
	}

	async function copy(what: 'key' | 'curl') {
		if (!fresh) return;
		try {
			await navigator.clipboard.writeText(what === 'key' ? fresh.key : (example ?? ''));
			copied = what;
		} catch {
			copied = null;
		}
	}

	async function revoke(key: ApiKey) {
		if (confirmingId !== key.id) {
			confirmingId = key.id;
			return;
		}
		busyId = key.id;
		errorKey = null;
		try {
			await deleteApiKey(token(), key.id);
			keys = keys.filter((k) => k.id !== key.id);
			if (fresh?.id === key.id) fresh = null;
		} catch {
			errorKey = 'api_keys.delete_failed';
		} finally {
			busyId = null;
			confirmingId = null;
		}
	}

	const when = (iso: string) => new Date(iso).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
	const day = (iso: string) => new Date(iso).toLocaleDateString(undefined, { dateStyle: 'medium' });

	function libraryNames(ids: string[]): string {
		const names = ids.map((id) => libraries.find((l) => l.id === id)).filter((l) => l !== undefined).map((l) => libraryLabel(l));
		return names.length > 0 ? names.join(', ') : t('api_keys.limit_no_library');
	}

	/** The limits of a key in words. */
	function limitsOf(key: ApiKey): string[] {
		const l = key.limits;
		const out: string[] = [];
		if (l.libraries) out.push(t('api_keys.limit_libraries', { names: libraryNames(l.libraries) }));
		if (l.max_age_rating !== null) out.push(t('api_keys.limit_age', { age: l.max_age_rating }));
		if (l.allowed_ips) out.push(t('api_keys.limit_addresses', { list: l.allowed_ips.join(', ') }));
		if (l.rate_limit !== null) out.push(t('api_keys.limit_rate', { count: l.rate_limit }));
		if (l.show_paths) out.push(t('api_keys.limit_paths'));
		if (l.show_report_authors) out.push(t('api_keys.limit_authors'));
		return out;
	}

	const button =
		'rounded-md border border-neutral-700 px-3 py-1.5 text-sm whitespace-nowrap text-neutral-200 transition-colors hover:border-gold-dim disabled:opacity-50';
</script>

<main class="min-h-screen bg-base px-4 py-12 md:px-8">
	<div class="mx-auto max-w-5xl">
		<div class="flex flex-wrap items-start justify-between gap-3">
			<div class="min-w-0 flex-1">
				<h1 class="flex items-center gap-2 text-2xl font-semibold text-neutral-100"><Icon name="key_round" class="size-6 shrink-0 text-gold" />{t('api_keys.title')}</h1>
				<p class="mt-1 text-sm text-neutral-400">{t('api_keys.subtitle', { header: API_KEY_HEADER })}</p>
			</div>
			<button
				type="button"
				class="flex items-center gap-1.5 rounded-md bg-gold px-4 py-2 text-sm font-medium text-black transition-colors hover:bg-gold-dim"
				onclick={() => (editing = 'new')}><Icon name="key" class="size-4" />{t('api_keys.new_key')}</button
			>
		</div>
		<p class="mt-3 text-sm text-neutral-400">
			<a href={resolve('/admin/notifications')} class="text-gold hover:underline">{t('api_keys.to_targets')}</a>
		</p>

		{#if errorKey}<p role="alert" class="mt-3 text-sm text-red-400">{t(errorKey)}</p>{/if}

		{#if fresh}
			<section class="mt-4 rounded-lg bg-black/40 p-4 ring-1 ring-gold/40" aria-labelledby="new-key-title">
				<h2 id="new-key-title" class="text-sm font-semibold text-gold">{t('api_keys.new_title', { name: fresh.name })}</h2>
				<p class="mt-1 text-xs text-neutral-400">{t('api_keys.new_hint')}</p>
				<div class="mt-3 flex flex-wrap items-center gap-2">
					<code class="min-w-0 flex-1 rounded bg-white/5 px-2 py-1.5 text-xs break-all" data-testid="new-key">{fresh.key}</code>
					<button type="button" class={button} onclick={() => copy('key')}>{copied === 'key' ? t('api_keys.copied') : t('api_keys.copy')}</button>
				</div>
				{#if fresh.scopes.includes('iptv')}
					<p class="mt-3 mb-1 text-xs text-neutral-400">{t('api_keys.iptv_example')}</p>
					<pre class="overflow-x-auto rounded bg-black/40 p-3 text-xs text-neutral-300">{`${origin}/iptv/channels.m3u?key=${fresh.key}`}</pre>
					<p class="mt-1 text-xs text-amber-400">{t('tv_admin.export_warning')}</p>
				{/if}
				{#if example}
					<p class="mt-3 mb-1 text-xs text-neutral-400">{t('api_keys.example')}</p>
					<div class="flex flex-wrap items-start gap-2">
						<pre class="min-w-0 flex-1 overflow-x-auto rounded bg-black/40 p-3 text-xs text-neutral-300">{example}</pre>
						<button type="button" class={button} onclick={() => copy('curl')}>{copied === 'curl' ? t('api_keys.copied') : t('api_keys.copy')}</button>
					</div>
				{/if}
			</section>
		{/if}

		<section class="mt-8" aria-labelledby="keys-title">
			<h2 id="keys-title" class="mb-3 text-lg font-semibold text-neutral-100">{t('api_keys.list_title')}</h2>
			{#if loading}
				<p class="text-sm text-neutral-400">{t('admin.loading')}</p>
			{:else if loadFailed}
				<p class="text-sm text-red-400">{t('admin.load_failed')}</p>
			{:else if keys.length === 0}
				<p class="text-sm text-neutral-400">{t('api_keys.none')}</p>
			{:else}
				<div class="overflow-x-auto rounded-lg ring-1 ring-white/10">
					<table class="w-full text-left text-sm">
						<thead class="bg-white/5 text-neutral-300">
							<tr>
								<th class="p-3 font-medium">{t('api_keys.col_name')}</th>
								<th class="p-3 font-medium">{t('api_keys.col_scopes')}</th>
								<th class="p-3 font-medium">{t('api_keys.col_limits')}</th>
								<th class="p-3 font-medium whitespace-nowrap">{t('api_keys.col_last_used')}</th>
								<th class="p-3 font-medium whitespace-nowrap">{t('api_keys.col_requests')}</th>
								<th class="p-3"><span class="sr-only">{t('api_keys.col_actions')}</span></th>
							</tr>
						</thead>
						<tbody>
							{#each keys as key (key.id)}
								<tr class="border-t border-white/5 align-top">
									<td class="p-3 text-neutral-100">
										{key.name}
										<span class="block font-mono text-xs text-neutral-500">{key.prefix ? `${key.prefix}…` : '—'}</span>
										<span class="block text-xs text-neutral-500">{t('api_keys.created', { date: day(key.created_at) })}</span>
										{#if key.limits.expires_at}
											<span class="block text-xs {expired(key.limits) ? 'text-red-300' : 'text-neutral-500'}"
												>{t(expired(key.limits) ? 'api_keys.expired' : 'api_keys.expires', { date: day(key.limits.expires_at) })}</span
											>
										{/if}
									</td>
									<td class="p-3 text-xs text-neutral-300">{key.scopes.map((s) => t(`api_keys.scope.${s}`)).join(', ')}</td>
									<td class="p-3 text-xs text-neutral-400">
										{#each limitsOf(key) as limit (limit)}<span class="block">{limit}</span>{:else}{t('api_keys.no_limits')}{/each}
									</td>
									<td class="p-3 whitespace-nowrap">
										{#if key.last_used_at}
											<span class="text-neutral-200">{when(key.last_used_at)}</span>
											{#if key.last_ip}<span class="block font-mono text-xs text-neutral-500">{key.last_ip}</span>{/if}
										{:else}
											<span class="text-neutral-500">{t('api_keys.never_used')}</span>
										{/if}
									</td>
									<td class="p-3 whitespace-nowrap">
										<button
											type="button"
											class="text-left text-neutral-200 hover:text-gold"
											aria-expanded={openId === key.id}
											aria-label={t('api_keys.show_usage', { name: key.name })}
											onclick={() => (openId = openId === key.id ? null : key.id)}
										>
											{key.requests_24h}
											{#if key.errors_24h > 0}<span class="block text-xs text-amber-300">{t('api_keys.errors_24h', { count: key.errors_24h })}</span>{/if}
										</button>
									</td>
									<td class="p-3">
										<div class="flex justify-end gap-2">
											<button type="button" class={button} disabled={busyId === key.id} onclick={() => (editing = key)}>{t('api_keys.edit')}</button>
											<button
												type="button"
												disabled={busyId === key.id}
												onclick={() => revoke(key)}
												class="rounded-md border px-3 py-1.5 text-sm whitespace-nowrap transition-colors disabled:opacity-50 {confirmingId === key.id
													? 'border-red-400 bg-red-400/10 text-red-300'
													: 'border-neutral-700 text-neutral-200 hover:border-red-400 hover:text-red-300'}"
											>
												{confirmingId === key.id ? t('api_keys.confirm_revoke') : t('api_keys.revoke')}
											</button>
										</div>
									</td>
								</tr>
								{#if openId === key.id}
									<tr class="bg-black/30"><td colspan="6" class="p-4"><KeyUsage token={token()} id={key.id} /></td></tr>
								{/if}
							{/each}
						</tbody>
					</table>
				</div>
			{/if}
		</section>

		<section class="mt-8 rounded-lg border border-white/10 bg-surface/60 p-4 text-sm text-neutral-300">
			<h2 class="font-semibold text-neutral-100">{t('api_keys.usage_title')}</h2>
			<p class="mt-1 text-neutral-400">{t('api_keys.usage_hint')}</p>
			<dl class="mt-3 grid gap-3 sm:grid-cols-2">
				{#each KEY_SCOPES as scope (scope)}
					<div>
						<dt class="text-neutral-200">{t(`api_keys.scope.${scope}`)}</dt>
						{#each SCOPE_ENDPOINTS[scope] as endpoint (endpoint)}<dd><code class="text-xs break-all text-neutral-400">{endpoint}</code></dd>{/each}
					</div>
				{/each}
			</dl>
		</section>
	</div>
</main>

{#if editing}
	<KeyForm
		token={token()}
		{libraries}
		existing={editing === 'new' ? null : editing}
		onclose={() => (editing = null)}
		oncreated={created}
		onsaved={() => {
			editing = null;
			void load();
		}}
	/>
{/if}
