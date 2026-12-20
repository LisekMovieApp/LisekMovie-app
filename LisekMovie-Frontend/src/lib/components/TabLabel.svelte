<!--
  Faza 44: the inside of a tab: icon and label on one line (flex, so the
  icon sits on the text's centre in every browser and zoom), then any
  counters. The icon is decorative; the label stays the tab's name.
  `compact`: below 640 px only the icon shows; the label is still there
  for screen readers (sr-only) and the tab carries it as a tooltip.
  `relative` keeps that hidden label inside the scrolling strip; without it
  the absolutely placed text widened the page on phones.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon, { type IconName } from './Icon.svelte';

	let {
		icon,
		label,
		compact = false,
		children
	}: { icon: IconName; label: string; compact?: boolean; children?: Snippet } = $props();
</script>

<span class="relative inline-flex items-center gap-2 leading-5" data-tab-label>
	<Icon name={icon} class="size-4 shrink-0" />
	<span class={compact ? 'max-sm:sr-only' : ''}>{label}</span>
	{@render children?.()}
</span>
