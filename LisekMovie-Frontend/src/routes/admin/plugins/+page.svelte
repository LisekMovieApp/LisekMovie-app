<!--
  Admin Panel — plugins tab: the metadata-provider registry (TMDB, TheTVDB,
  IMDb, OMDb, AniList, aniDB, aniSearch, IMVDb, VGMdb, TheAudioDB) with
  enable/disable, a priority number, what each provider covers and needs,
  and a gear button opening `ProviderConfigModal` to set/clear an API key. Data loads client-side
  (via `onMount`) rather than through a `+page.ts` load function — this
  page's own `+layout.ts` guard already keeps non-admins out using data the
  root layout resolved server-side, but the provider list/mutations
  themselves reuse the same "get the token from the cookie, build the auth
  header" pattern `UserMenu.svelte`'s logout already established, rather
  than threading the session token through another layer of load functions
  just for this one page.

  Faza 21: below the list, the metadata language order
  (`MetadataLanguagesPanel`). Plugins are asked in priority order; when
  the first one lacks a synopsis, poster or genres, the next ones fill
  the gaps.

  Faza 34: providers are cards in a grid (1–4 columns, also on 21:9), grouped
  by what they cover (films/series, anime, music videos, music, games),
  each with the provider's logo tile (`ProviderLogo`, dimmed when the
  plugin is off). A footer credits the metadata sources and links to the
  About page with the providers' required attribution.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import Icon from '$lib/components/Icon.svelte';
	import { t } from '$lib/i18n';
	import { getSessionCookieClientSide } from '$lib/auth';
	import { fetchProviders, updateProvider, type ProviderConfig } from '$lib/admin/providers';
	import ProviderConfigModal from '$lib/components/ProviderConfigModal.svelte';
	import MetadataLanguagesPanel from '$lib/components/MetadataLanguagesPanel.svelte';
	import ExtendedMetadataPanel from '$lib/components/ExtendedMetadataPanel.svelte';
	import ProviderLogo from '$lib/components/ProviderLogo.svelte';
	import { groupProviders } from '$lib/providers';
	import { resolve } from '$app/paths';

	let providers: ProviderConfig[] = $state([]);
	let loading = $state(true);
	let loadFailed = $state(false);
	let busyProviderKey: string | null = $state(null);
	let updateFailedFor: string | null = $state(null);
	let configuring: ProviderConfig | null = $state(null);
	const groups = $derived(groupProviders(providers));

	async function load() {
		const token = getSessionCookieClientSide();
		if (!token) return;

		loading = true;
		loadFailed = false;
		try {
			providers = await fetchProviders(token);
		} catch {
			loadFailed = true;
		} finally {
			loading = false;
		}
	}

	onMount(load);

	async function applyUpdate(provider: ProviderConfig, enabled: boolean, priority: number) {
		const token = getSessionCookieClientSide();
		if (!token) return;

		busyProviderKey = provider.provider_key;
		updateFailedFor = null;
		try {
			await updateProvider(token, provider.provider_key, enabled, priority);
			provider.enabled = enabled;
			provider.priority = priority;
		} catch {
			updateFailedFor = provider.provider_key;
		} finally {
			busyProviderKey = null;
		}
	}

	function handleToggle(provider: ProviderConfig) {
		applyUpdate(provider, !provider.enabled, provider.priority);
	}

	function handlePriorityInput(provider: ProviderConfig, event: Event) {
		const value = Number((event.target as HTMLInputElement).value);
		if (Number.isNaN(value)) return;
		applyUpdate(provider, provider.enabled, value);
	}
</script>

<main class="min-h-screen bg-base px-4 py-12 md:px-8">
	<div class="mx-auto max-w-[110rem]">
		<div class="max-w-2xl">
			<h1 class="flex items-center gap-2 text-2xl font-semibold text-neutral-100">
				<Icon name="puzzle" class="size-6 shrink-0 text-gold" />{t('admin.plugins_title')}
			</h1>
			<p class="mt-1 text-sm text-neutral-400">{t('admin.plugins_subtitle')}</p>
			<p class="mt-2 text-xs text-neutral-500">{t('admin.plugins_order_hint')}</p>
			<p class="mt-1 text-xs text-neutral-500">{t('admin.plugins_cascade_hint')}</p>
		</div>

		{#if loading}
			<p class="mt-8 text-sm text-neutral-400">{t('admin.loading')}</p>
		{:else if loadFailed}
			<p class="mt-8 text-sm text-red-400">{t('admin.load_failed')}</p>
		{:else}
			{#each groups as entry (entry.group)}
				<section class="mt-8" aria-labelledby="plugin-group-{entry.group}">
					<h2
						id="plugin-group-{entry.group}"
						class="text-sm font-semibold tracking-wide text-neutral-400 uppercase"
					>
						{t(`admin.plugin_groups.${entry.group}`)}
					</h2>
					<ul class="plugin-grid mt-3 grid gap-3">
						{#each entry.items as provider (provider.provider_key)}
							<li
								class="flex h-full flex-col gap-4 rounded-lg border border-white/10 bg-surface/60 p-4"
								data-provider={provider.provider_key}
							>
								<div class="flex min-w-0 items-start gap-4">
									<ProviderLogo
										provider={provider.provider_key}
										name={provider.display_name}
										disabled={!provider.enabled}
									/>
									<div class="flex min-w-0 flex-col gap-2">
										<div class="flex flex-wrap items-center gap-2">
											<span class="font-medium text-neutral-100">{provider.display_name}</span>
											<span
												class="rounded-full px-2 py-0.5 text-xs {provider.is_configured
													? 'bg-gold/15 text-gold'
													: 'bg-white/10 text-neutral-400'}"
											>
												{provider.is_configured
													? t('admin.status_configured')
													: t('admin.status_not_configured')}
											</span>
											{#if provider.stage !== 'full'}
												<span
													title={provider.stage === 'skeleton'
														? t('admin.stage_skeleton_hint')
														: provider.stage === 'experimental'
															? t('admin.stage_experimental_hint')
															: undefined}
													class="rounded-full border px-2 py-0.5 text-xs {provider.stage ===
													'skeleton'
														? 'border-amber-400/40 text-amber-300'
														: 'border-white/15 text-neutral-400'}"
												>
													{t(`admin.stage.${provider.stage}`)}
												</span>
											{/if}
											{#if provider.enabled && provider.last_state}
												<span
													title={t(`admin.provider_test.${provider.last_state}`)}
													class="rounded-full border px-2 py-0.5 text-xs {provider.last_state ===
													'ok'
														? 'border-emerald-400/30 text-emerald-300'
														: 'border-red-400/40 text-red-300'}"
												>
													{t(`admin.provider_state.${provider.last_state}`)}
												</span>
											{/if}
										</div>
										<div class="flex flex-wrap items-center gap-1.5 text-xs text-neutral-400">
											{#each provider.covers as cover (cover)}
												<span class="rounded bg-white/5 px-1.5 py-0.5">
													{t(`admin.covers.${cover}`)}
												</span>
											{/each}
											<span class="text-neutral-500">
												· {t(`admin.key_requirement.${provider.key_requirement}`)}
											</span>
										</div>
									</div>
								</div>

								<div
									class="mt-auto flex flex-wrap items-center justify-end gap-4 border-t border-white/5 pt-3"
								>
									<label class="flex items-center gap-2 text-sm text-neutral-300">
										{t('admin.enabled')}
										<input
											type="checkbox"
											checked={provider.enabled}
											disabled={busyProviderKey === provider.provider_key}
											onchange={() => handleToggle(provider)}
											class="size-4 rounded border-neutral-600 bg-black text-gold accent-gold"
										/>
									</label>

									<label class="flex items-center gap-2 text-sm text-neutral-300">
										{t('admin.priority')}
										<input
											type="number"
											value={provider.priority}
											disabled={busyProviderKey === provider.provider_key}
											onchange={(event) => handlePriorityInput(provider, event)}
											class="w-16 rounded-md border border-neutral-700 bg-black px-2 py-1 text-neutral-100 focus:border-gold"
										/>
									</label>

									<button
										type="button"
										aria-label={t('admin.configure')}
										onclick={() => (configuring = provider)}
										class="rounded-md border border-neutral-700 p-1.5 text-neutral-300 transition-colors hover:border-gold-dim hover:text-gold"
									>
										<svg
											viewBox="0 0 24 24"
											fill="none"
											stroke="currentColor"
											stroke-width="2"
											class="size-4"
										>
											<path
												d="M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8Z"
												stroke-linecap="round"
												stroke-linejoin="round"
											/>
											<path
												d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z"
												stroke-linecap="round"
												stroke-linejoin="round"
											/>
										</svg>
									</button>
								</div>

								{#if updateFailedFor === provider.provider_key}
									<p class="mt-2 text-sm text-red-400">{t('admin.update_failed')}</p>
								{/if}
							</li>
						{/each}
					</ul>
				</section>
			{/each}
		{/if}

		<div class="max-w-2xl">
			<MetadataLanguagesPanel />
			<ExtendedMetadataPanel />
		</div>

		<footer class="mt-12 border-t border-white/10 pt-4 text-xs text-neutral-500">
			<p>
				{t('admin.plugins_attribution')}
				<a href={resolve('/about')} class="text-neutral-300 underline hover:text-gold">
					{t('about.sources_link')}
				</a>
			</p>
		</footer>
	</div>
</main>

{#if configuring}
	<ProviderConfigModal provider={configuring} onClose={() => (configuring = null)} onSaved={load} />
{/if}

<style>
	.plugin-grid {
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 24rem), 1fr));
	}
</style>
