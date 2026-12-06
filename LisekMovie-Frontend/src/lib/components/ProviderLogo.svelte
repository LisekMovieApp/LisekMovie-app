<!--
  Faza 34: a metadata provider's logo on a fixed 16:9 tile. Every tile has
  the same size whatever the logo's shape; the logo is scaled with
  `object-fit: contain` inside a per-logo padding (`inset`) that evens out
  the optical size of wide wordmarks vs. compact marks. The logo itself is
  never recoloured — contrast comes from the tile background (`tone`:
  shared dark tile, light tile, or the logo's own card). An unknown
  provider, or one without a logo file, gets an initials tile instead.

  With `link`, the tile is a link to the provider's home page in a new tab
  (`rel="noopener noreferrer"`), labelled "<name> website, opens in a new
  tab". `disabled` dims the tile (opacity only, no colour change).
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import { providerBrand, providerInitials, providerLogoUrl } from '$lib/providers';

	interface Props {
		/** Provider key or name — any spelling (`tvdb`, `TheTVDB`). */
		provider: string;
		/** Display name to use when the provider is unknown to the brand map. */
		name?: string;
		size?: 'sm' | 'lg';
		link?: boolean;
		disabled?: boolean;
		class?: string;
	}

	let {
		provider,
		name,
		size = 'sm',
		link = false,
		disabled = false,
		class: className = ''
	}: Props = $props();

	const SIZES = {
		sm: { box: 'w-28', width: 112, height: 63 },
		lg: { box: 'w-40', width: 160, height: 90 }
	} as const;

	const brand = $derived(providerBrand(provider));
	const label = $derived(brand?.name ?? name ?? provider);
	const src = $derived(providerLogoUrl(provider));
	const tone = $derived(brand?.tone ?? 'dark');
	const inset = $derived(brand?.inset ?? 12);
	const dims = $derived(SIZES[size]);
	const href = $derived(link ? (brand?.homepage ?? null) : null);
	const toneClass = $derived(
		tone === 'light'
			? 'bg-neutral-100 border-black/10'
			: tone === 'card'
				? 'bg-neutral-950 border-white/10'
				: 'bg-neutral-950 border-white/10'
	);
	const tileClass = $derived(
		`provider-tile relative flex aspect-video shrink-0 items-center justify-center overflow-hidden rounded-md border ${dims.box} ${toneClass} ${disabled ? 'opacity-40' : ''} ${className}`
	);
</script>

{#snippet tile()}
	{#if src}
		<img
			{src}
			alt={t('providers.logo_alt', { name: label })}
			width={dims.width}
			height={dims.height}
			loading="lazy"
			decoding="async"
			draggable="false"
			class="size-full object-contain"
			style:padding="{inset}%"
			data-tone={tone}
		/>
	{:else}
		<span
			role="img"
			aria-label={t('providers.logo_alt', { name: label })}
			class="font-semibold tracking-wide text-neutral-300 select-none {size === 'lg'
				? 'text-2xl'
				: 'text-lg'}"
			data-fallback="true">{providerInitials(label)}</span
		>
	{/if}
{/snippet}

{#if href}
	<!-- eslint-disable svelte/no-navigation-without-resolve -->
	<a
		{href}
		target="_blank"
		rel="noopener noreferrer"
		aria-label={t('providers.open_site', { name: label })}
		title={t('providers.open_site', { name: label })}
		class="{tileClass} transition-[border-color,box-shadow] hover:border-gold-dim focus-visible:outline-2 focus-visible:outline-gold"
	>
		{@render tile()}
	</a>
	<!-- eslint-enable svelte/no-navigation-without-resolve -->
{:else}
	<div class={tileClass}>
		{@render tile()}
	</div>
{/if}
