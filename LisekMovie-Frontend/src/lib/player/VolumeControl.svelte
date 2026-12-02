<!--
  Faza 31 — the mute button and volume slider shared by the film player and
  the live TV player. It only shows the state and reports what the viewer
  asked for; the player applies it to its media element.
-->
<script lang="ts">
	import { t } from '$lib/i18n';
	import Icon from '$lib/components/Icon.svelte';
	import { volumeIconOf } from './volume';

	let {
		volume,
		muted,
		onlevel,
		ontoggle,
		buttonClass = '',
		sliderClass = '',
		iconClass = 'size-7'
	}: {
		volume: number;
		muted: boolean;
		onlevel: (value: number) => void;
		ontoggle: () => void;
		buttonClass?: string;
		sliderClass?: string;
		iconClass?: string;
	} = $props();

	const heard = $derived(muted ? 0 : volume);
</script>

<div class="group/volume flex items-center" data-testid="volume-control">
	<button
		type="button"
		class={buttonClass}
		aria-label={muted ? t('player.unmute') : t('player.mute')}
		aria-pressed={muted}
		onclick={ontoggle}
	>
		<Icon name={volumeIconOf({ volume, muted })} class={iconClass} />
	</button>
	<input
		type="range"
		min="0"
		max="1"
		step="0.05"
		value={heard}
		aria-label={t('player.volume')}
		aria-valuetext={`${Math.round(heard * 100)}%`}
		class="volume {sliderClass}"
		oninput={(event) => onlevel(Number(event.currentTarget.value))}
	/>
</div>

<style>
	.volume {
		accent-color: var(--color-gold);
		touch-action: none;
	}
</style>
