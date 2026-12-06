<!--
  Faza 34: "About" page, open to every signed-in account (user menu →
  About). Its "Metadata sources" section is the app's credits for the
  metadata providers: every supported provider's logo (a link to its
  site), TMDB's required notice next to the TMDB logo (smaller than the
  app's own logo, as TMDB asks), TheTVDB's attribution with a direct link
  to TheTVDB.com, and a trademark note. The providers' own sentences stay
  verbatim in English (`TMDB_NOTICE`, `TVDB_NOTICE`), with a translation
  under them where the interface language differs.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import logoText from '$lib/assets/logo_text.svg';
	import ProviderLogo from '$lib/components/ProviderLogo.svelte';
	import { PROVIDER_BRANDS, TMDB_NOTICE, TVDB_NOTICE, TVDB_SUBSCRIBE_URL } from '$lib/providers';

	const brands = Object.values(PROVIDER_BRANDS);
	const tvdbHome = PROVIDER_BRANDS.tvdb.homepage;
	const tvdbHomeLabel = 'TheTVDB.com';
	const tmdbTranslation = $derived(t('about.tmdb_translation'));
	const tvdbTranslation = $derived(t('about.tvdb_translation'));
</script>

<svelte:head>
	<title>{t('about.title')} · LisekMovie</title>
</svelte:head>

<main class="min-h-screen bg-base px-4 pt-24 pb-16 md:px-8 md:pt-28">
	<div class="mx-auto max-w-4xl">
		<h1 class="text-2xl font-semibold text-neutral-100">{t('about.title')}</h1>
		<div class="mt-6 flex flex-wrap items-center gap-6">
			<img src={logoText} alt="LisekMovie" width="240" height="60" class="h-16 w-auto" />
			<p class="max-w-xl text-sm text-neutral-400">{t('about.intro')}</p>
		</div>

		<section class="mt-12" aria-labelledby="about-sources">
			<h2 id="about-sources" class="text-lg font-semibold text-neutral-100">
				{t('about.sources_title')}
			</h2>
			<p class="mt-1 text-sm text-neutral-400">{t('about.sources_intro')}</p>

			<ul class="about-grid mt-6 grid gap-4">
				{#each brands as brand (brand.key)}
					<li class="flex flex-col items-center gap-2 text-center" data-provider={brand.key}>
						<ProviderLogo provider={brand.key} link />
						<span class="text-xs text-neutral-400">{brand.name}</span>
					</li>
				{/each}
			</ul>

			<div class="mt-10 flex flex-col gap-6">
				<div class="flex flex-wrap items-start gap-4" data-attribution="tmdb">
					<ProviderLogo provider="tmdb" link />
					<div class="min-w-0 flex-1 text-sm">
						<p class="text-neutral-200" lang="en">{TMDB_NOTICE}</p>
						{#if tmdbTranslation !== TMDB_NOTICE}
							<p class="mt-1 text-neutral-400">{tmdbTranslation}</p>
						{/if}
					</div>
				</div>

				<div class="flex flex-wrap items-start gap-4" data-attribution="tvdb">
					<ProviderLogo provider="tvdb" link />
					<div class="min-w-0 flex-1 text-sm">
						<p class="text-neutral-200" lang="en">{TVDB_NOTICE}</p>
						{#if tvdbTranslation !== TVDB_NOTICE}
							<p class="mt-1 text-neutral-400">{tvdbTranslation}</p>
						{/if}
						<p class="mt-2 flex flex-wrap gap-x-4 gap-y-1">
							<!-- eslint-disable svelte/no-navigation-without-resolve -->
							<a
								href={tvdbHome}
								target="_blank"
								rel="noopener noreferrer"
								aria-label={t('providers.open_site', { name: 'TheTVDB' })}
								class="text-gold underline-offset-2 hover:underline">{tvdbHomeLabel}</a
							>
							<a
								href={TVDB_SUBSCRIBE_URL}
								target="_blank"
								rel="noopener noreferrer"
								class="text-gold underline-offset-2 hover:underline">{t('about.tvdb_subscribe')}</a
							>
							<!-- eslint-enable svelte/no-navigation-without-resolve -->
						</p>
					</div>
				</div>
			</div>

			<p class="mt-10 border-t border-white/10 pt-4 text-xs text-neutral-500">
				{t('about.trademarks')}
			</p>
		</section>
	</div>
</main>

<style>
	.about-grid {
		grid-template-columns: repeat(auto-fill, minmax(8rem, 1fr));
	}
</style>
