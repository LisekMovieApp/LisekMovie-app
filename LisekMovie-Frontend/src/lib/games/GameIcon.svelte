<!--
  Faza 38 — icons of the games and achievements (SVG paths drawn for
  Lisek, never emoji). 24×24, stroke-based like `Icon.svelte`.
-->
<script lang="ts" module>
	export const GAME_ICONS = {
		feather: 'M20 4c-7 0-12 5-13 12l-3 4M7 16c4 0 8-2 10-6M9 12h5',
		wings: 'M12 13c-3-5-7-6-10-5 2 4 5 6 10 5Zm0 0c3-5 7-6 10-5-2 4-5 6-10 5ZM12 13v6',
		wave: 'M3 12c2-4 4-4 6 0s4 4 6 0 4-4 6 0M3 18c2-4 4-4 6 0s4 4 6 0 4-4 6 0',
		storm: 'M7 15a4 4 0 0 1 .5-8A6 6 0 0 1 19 9a3 3 0 0 1-1 6M13 13l-3 5h4l-2 4',
		bolt: 'M13 2 4 14h7l-1 8 9-12h-7l1-8Z',
		shield: 'M12 3 5 6v6c0 4.5 3 8 7 9 4-1 7-4.5 7-9V6l-7-3Z',
		repeat: 'M4 12a8 8 0 0 1 14-5l2 2M20 12a8 8 0 0 1-14 5l-2-2M20 4v5h-5M4 20v-5h5',
		tail: 'M4 18c3 0 4-3 6-3s3 2 5 2 4-4 5-8c-2 1-4 1-5 3-1-3-3-4-5-4',
		drumstick: 'M15 4a5 5 0 0 1 3 9l-5 1-3 3a2 2 0 1 1-3-1 2 2 0 1 1-1-3l3-3 1-5a5 5 0 0 1 5-1Z',
		rock: 'M3 19 7 9l4 3 3-6 7 13H3Z',
		flag: 'M5 21V4m0 0h11l-2 4 2 4H5',
		star: 'm12 3 2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9L12 3Z',
		eye: 'M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12Zm10 3a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z',
		target:
			'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18Zm0-4a5 5 0 1 0 0-10 5 5 0 0 0 0 10Zm0-4a1 1 0 1 0 0-2 1 1 0 0 0 0 2Z',
		episodes: 'M4 6h16M4 12h16M4 18h10M18 16l3 2-3 2v-4Z',
		crown: 'm3 8 4 4 5-7 5 7 4-4-2 11H5L3 8Z',
		calendar: 'M4 6h16v14H4V6Zm0 4h16M8 3v5m8-5v5',
		magnifier: 'M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14Zm5-2 5 5',
		controller:
			'M7 9h10a4 4 0 0 1 4 4l1 4a2 2 0 0 1-3.5 1.5L16 16H8l-2.5 2.5A2 2 0 0 1 2 17l1-4a4 4 0 0 1 4-4Zm1 2v4m-2-2h4m5-1h.01M17 14h.01',
		flame: 'M12 22c4 0 7-3 7-7 0-5-5-7-5-12-3 2-5 5-5 8-1-1-2-2-2-4-2 2-2 5-2 8 0 4 3 7 7 7Z',
		moon: 'M20 15A8 8 0 0 1 9 4a8 8 0 1 0 11 11Z',
		clock: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18Zm0-13v4l3 2',
		trophy:
			'M8 4h8v5a4 4 0 0 1-8 0V4Zm0 2H4a4 4 0 0 0 4 4m8-4h4a4 4 0 0 1-4 4m-4 3v4m-4 4h8l-1-4h-6l-1 4Z',
		fox: 'M4 4l4 5h8l4-5-1 9-7 7-7-7-1-9Zm5 8h.01M15 12h.01M11 16h2',
		balloon: 'M12 3a6 6 0 0 1 6 6c0 4-3 7-6 7s-6-3-6-7a6 6 0 0 1 6-6Zm0 13v5',
		pause: 'M8 5v14M16 5v14',
		lock: 'M7 11V8a5 5 0 0 1 10 0v3M5 11h14v10H5V11Z',
		// Faza 40: icons of the new achievements.
		film: 'M4 4h16v16H4V4Zm4 0v16m8-16v16M4 8h4m-4 4h4m-4 4h4m8-8h4m-4 4h4m-4 4h4',
		hourglass: 'M6 3h12M6 21h12M7 3c0 5 10 6 10 9s-10 4-10 9M17 3c0 5-10 6-10 9s10 4 10 9',
		infinity:
			'M12 12c-2-3-4-4-6-4a4 4 0 0 0 0 8c2 0 4-1 6-4Zm0 0c2 3 4 4 6 4a4 4 0 0 0 0-8c-2 0-4 1-6 4Z',
		medal:
			'M8 3h8l-2 6h-4L8 3Zm4 18a6 6 0 1 0 0-12 6 6 0 0 0 0 12Zm0-8 1 2h2l-1.5 1.5.5 2-2-1-2 1 .5-2L9 15h2l1-2Z',
		mirror: 'M12 3v18M9 6 4 12l5 6M15 6l5 6-5 6',
		oops: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18ZM8 9l2 2m0-2-2 2m6-2 2 2m0-2-2 2m-6 6c2-2 6-2 8 0',
		sparkle: 'M12 3c1 5 3 7 8 8-5 1-7 3-8 8-1-5-3-7-8-8 5-1 7-3 8-8Zm7-1v4m-2-2h4',
		spiral:
			'M12 12a1 1 0 1 1 1-1c0 2-2 3-3 3a3 3 0 0 1-3-3 5 5 0 0 1 5-5 7 7 0 0 1 7 7 9 9 0 0 1-9 9',
		sunrise: 'M3 18h18M6 18a6 6 0 0 1 12 0M12 4v4M4.9 9.9l1.4 1.4M19.1 9.9l-1.4 1.4M8 21h8'
	} as const;
	export type GameIconName = keyof typeof GAME_ICONS;
</script>

<script lang="ts">
	let { name, class: className = 'size-5' }: { name: string; class?: string } = $props();
	const d = $derived(GAME_ICONS[name as GameIconName] ?? GAME_ICONS.star);
</script>

<svg
	viewBox="0 0 24 24"
	fill="none"
	stroke="currentColor"
	stroke-width="2"
	stroke-linecap="round"
	stroke-linejoin="round"
	class={className}
	aria-hidden="true"
>
	<path {d} />
</svg>
