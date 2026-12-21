<!--
  Inline SVG icons on a 24x24 grid, stroked or filled with `currentColor`,
  so they follow text colour, hover and focus states. Decorative: the
  button around an icon carries the accessible name.

  Faza 44: the icons after `copy` (and `dashboard`, `users`, `cpu`, `bell`,
  `bell_off`, `tv`, `server`, redrawn) come from Lucide (ISC licence,
  https://lucide.dev): stroke 2, round caps and joins, the same look as the
  icons drawn for Lisek. Each is one path, so the component stays as is.
-->
<script lang="ts" module>
	export type IconName =
		| 'play'
		| 'pause'
		| 'rewind'
		| 'forward'
		| 'volume'
		| 'volume_low'
		| 'muted'
		| 'fullscreen'
		| 'fullscreen_exit'
		| 'subtitles'
		| 'tune'
		| 'pip'
		| 'back'
		| 'chevron_left'
		| 'chevron_right'
		| 'check'
		| 'info'
		| 'close'
		| 'menu'
		| 'plus'
		| 'next'
		| 'stack'
		| 'lock'
		| 'download'
		| 'external'
		| 'heart'
		| 'heart_filled'
		| 'more'
		| 'star'
		| 'replay'
		| 'search'
		| 'refresh'
		| 'user'
		| 'settings'
		| 'shield'
		| 'logout'
		| 'camera'
		| 'trash'
		| 'globe'
		| 'key'
		| 'film'
		| 'concert'
		| 'music'
		| 'headphones'
		| 'book'
		| 'previous'
		| 'shuffle'
		| 'repeat'
		| 'queue'
		| 'bookmark'
		| 'moon'
		| 'chevron_up'
		| 'chevron_down'
		| 'undo'
		| 'redo'
		| 'alert'
		| 'smartphone'
		| 'monitor'
		| 'code'
		| 'help'
		| 'pencil'
		| 'memory'
		| 'drive'
		| 'activity'
		| 'network'
		| 'message'
		| 'home'
		| 'gpu'
		| 'stop'
		| 'copy'
		| 'dashboard'
		| 'users'
		| 'cpu'
		| 'bell'
		| 'bell_off'
		| 'tv'
		| 'server'
		| 'puzzle'
		| 'chart_column'
		| 'key_round'
		| 'monitor_smartphone'
		| 'images'
		| 'gamepad'
		| 'library'
		| 'triangle_alert'
		| 'flag'
		| 'scroll_text'
		| 'clapperboard'
		| 'list_filter'
		| 'satellite_dish'
		| 'calendar_range'
		| 'calendar_clock'
		| 'gauge'
		| 'monitor_play'
		| 'log_in'
		| 'sliders'
		| 'palette'
		| 'megaphone'
		| 'list_video'
		| 'audio_lines'
		| 'shield_check'
		| 'share'
		| 'wrench'
		| 'list_plus'
		| 'upload'
		| 'file_x'
		| 'hard_drive'
		| 'link'
		| 'clock'
		| 'file_search';

	interface Shape {
		d: string;
		fill?: boolean;
		label?: string;
	}

	const SHAPES: Record<IconName, Shape> = {
		play: {
			d: 'M7 4.5v15a1 1 0 0 0 1.5.86l12.5-7.5a1 1 0 0 0 0-1.72L8.5 3.64A1 1 0 0 0 7 4.5z',
			fill: true
		},
		pause: { d: 'M6 4h4v16H6zM14 4h4v16h-4z', fill: true },
		rewind: { d: 'M4 12a8 8 0 1 0 2.4-5.7M4 4v4.5h4.5', label: '10' },
		forward: { d: 'M20 12a8 8 0 1 1-2.4-5.7M20 4v4.5h-4.5', label: '10' },
		volume: { d: 'M3 9.5v5h4l5 4.5v-14L7 9.5H3zM16 8.5a5 5 0 0 1 0 7M18.8 5.7a9 9 0 0 1 0 12.6' },
		volume_low: { d: 'M3 9.5v5h4l5 4.5v-14L7 9.5H3zM16 8.5a5 5 0 0 1 0 7' },
		muted: { d: 'M3 9.5v5h4l5 4.5v-14L7 9.5H3zM16 9.5l5 5M21 9.5l-5 5' },
		fullscreen: { d: 'M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5' },
		fullscreen_exit: { d: 'M9 4v5H4M15 4v5h5M15 20v-5h5M9 20v-5H4' },
		subtitles: {
			d: 'M3.5 5.5h17a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-17a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1zM6.5 14.5h4M13 14.5h4.5M6.5 11h7M15.5 11h2'
		},
		tune: { d: 'M4 7h9M17 7h3M15 5v4M4 17h3M11 17h9M9 15v4' },
		pip: {
			d: 'M3.5 5h17a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1h-17a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM12.5 11.5h6v5h-6z'
		},
		back: { d: 'M19 12H5M11 18l-6-6 6-6' },
		chevron_left: { d: 'M15 5l-7 7 7 7' },
		chevron_right: { d: 'M9 5l7 7-7 7' },
		chevron_up: { d: 'M5 15l7-7 7 7' },
		chevron_down: { d: 'M5 9l7 7 7-7' },
		undo: { d: 'M9 14L4.5 9.5 9 5M4.5 9.5h10a5 5 0 0 1 0 10H11' },
		redo: { d: 'M15 14l4.5-4.5L15 5M19.5 9.5h-10a5 5 0 0 0 0 10H13' },
		alert: { d: 'M12 4l9 15.5H3zM12 10v4.5M12 17.5v.5' },
		check: { d: 'M5 12.5l4.5 4.5L19 7.5' },
		info: { d: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v5.5M12 7.5v.5' },
		close: { d: 'M6 6l12 12M18 6L6 18' },
		menu: { d: 'M4 7h16M4 12h16M4 17h16' },
		plus: { d: 'M12 5v14M5 12h14' },
		next: { d: 'M5 4.5v15a.7.7 0 0 0 1.1.6L16 12.6a.7.7 0 0 0 0-1.2L6.1 3.9A.7.7 0 0 0 5 4.5zM17 4h2.5v16H17z', fill: true },
		stack: { d: 'M4 8.5h16v11H4zM6.5 6h11M9 3.5h6' },
		lock: { d: 'M6.5 10.5h11a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1zM8.5 10.5V7.5a3.5 3.5 0 0 1 7 0v3M12 14.5v2.5' },
		download: { d: 'M12 4v11M7.5 10.5L12 15l4.5-4.5M5 19.5h14' },
		heart: { d: 'M12 20.5s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.6a4.3 4.3 0 0 1 7.5 2.7c0 5.6-7.5 10.2-7.5 10.2z' },
		heart_filled: { d: 'M12 20.5s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.6a4.3 4.3 0 0 1 7.5 2.7c0 5.6-7.5 10.2-7.5 10.2z', fill: true },
		more: {
			d: 'M12 4.5a1.75 1.75 0 1 0 0 3.5 1.75 1.75 0 0 0 0-3.5zM12 10.25a1.75 1.75 0 1 0 0 3.5 1.75 1.75 0 0 0 0-3.5zM12 16a1.75 1.75 0 1 0 0 3.5 1.75 1.75 0 0 0 0-3.5z',
			fill: true
		},
		star: {
			d: 'M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z',
			fill: true
		},
		search: { d: 'M10.5 17.5a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM15.5 15.5L20.5 20.5' },
		replay: { d: 'M4 12a8 8 0 1 0 2.4-5.7M4 4v4.5h4.5' },
		external: { d: 'M14 4.5h5.5V10M19.5 4.5L11 13M17 14v4.5a1 1 0 0 1-1 1H5.5a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1H10' },
		refresh: { d: 'M20 11.5A8 8 0 0 0 6.3 6.3L4 8.5M4 4v4.5h4.5M4 12.5a8 8 0 0 0 13.7 5.2L20 15.5M20 20v-4.5h-4.5' },
		user: { d: 'M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM4.5 20a7.5 7.5 0 0 1 15 0' },
		settings: {
			d: 'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z'
		},
		shield: { d: 'M12 3.5l7 2.8v5.2c0 4.4-3 7.8-7 9-4-1.2-7-4.6-7-9V6.3zM9 12l2 2 4-4' },
		logout: { d: 'M14 4.5H6.5a1 1 0 0 0-1 1v13a1 1 0 0 0 1 1H14M10 12h10M16.5 8.5L20 12l-3.5 3.5' },
		camera: { d: 'M4.5 8a1 1 0 0 1 1-1h2.7l1.5-2h4.6l1.5 2h2.7a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1h-13a1 1 0 0 1-1-1zM12 16.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7z' },
		trash: { d: 'M4.5 7h15M9.5 7V4.5h5V7M6.5 7l1 12.5a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1L17.5 7M10 11v6M14 11v6' },
		globe: { d: 'M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM3.5 12h17M12 3.5c2.3 2.4 3.5 5.2 3.5 8.5s-1.2 6.1-3.5 8.5c-2.3-2.4-3.5-5.2-3.5-8.5S9.7 5.9 12 3.5z' },
		key: { d: 'M8.5 15.5a4 4 0 1 1 3.6-5.8L20 9.7V13h-2.5v2.5H15V13h-2.9a4 4 0 0 1-3.6 2.5z' },
		film: { d: 'M4.5 4.5h15v15h-15zM8 4.5v15M16 4.5v15M4.5 8H8M4.5 12H8M4.5 16H8M16 8h3.5M16 12h3.5M16 16h3.5' },
		concert: { d: 'M12 3.5a3 3 0 0 1 3 3v4a3 3 0 0 1-6 0v-4a3 3 0 0 1 3-3zM6.5 10.5a5.5 5.5 0 0 0 11 0M12 16v4.5M8.5 20.5h7' },
		music: { d: 'M9 18V5.5l11-2V16M9 18a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM20 16a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM9 9.5l11-2' },
		headphones: { d: 'M4 15v-3a8 8 0 0 1 16 0v3M4 15h3v5.5H5a1 1 0 0 1-1-1zM20 15h-3v5.5h2a1 1 0 0 0 1-1z' },
		book: { d: 'M5 4.5h10.5a2 2 0 0 1 2 2V20H7a2 2 0 0 1-2-2zM5 18a2 2 0 0 1 2-2h10.5M9 8h5' },
		previous: { d: 'M19 4.5v15a.7.7 0 0 1-1.1.6L8 12.6a.7.7 0 0 1 0-1.2l9.9-7.5a.7.7 0 0 1 1.1.6zM7 4H4.5v16H7z', fill: true },
		shuffle: { d: 'M4 7h3.5l9 10H20M4 17h3.5l2.5-2.8M14 9.8L16.5 7H20M17.5 4.5L20 7l-2.5 2.5M17.5 14.5L20 17l-2.5 2.5' },
		repeat: { d: 'M5 11V9a2 2 0 0 1 2-2h11M15.5 4.5L18 7l-2.5 2.5M19 13v2a2 2 0 0 1-2 2H6M8.5 19.5L6 17l2.5-2.5' },
		queue: { d: 'M4 6h12M4 11h12M4 16h7M15 15v5l4.5-2.5z' },
		bookmark: { d: 'M6.5 4h11v16.5L12 16.5l-5.5 4z' },
		moon: { d: 'M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10z' },
		smartphone: { d: 'M7.5 2.5h9a1.5 1.5 0 0 1 1.5 1.5v16a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 6 20V4a1.5 1.5 0 0 1 1.5-1.5zM11 18h2' },
		monitor: { d: 'M3.5 4.5h17a1 1 0 0 1 1 1V16a1 1 0 0 1-1 1h-17a1 1 0 0 1-1-1V5.5a1 1 0 0 1 1-1zM8.5 21h7M12 17v4' },
		code: { d: 'M8.5 7.5L4 12l4.5 4.5M15.5 7.5L20 12l-4.5 4.5M13.5 5l-3 14' },
		help: { d: 'M12 20.5a8.5 8.5 0 1 0 0-17 8.5 8.5 0 0 0 0 17zM9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .9-1 1.6v.6M12 17h.01' },
		pencil: { d: 'M15.5 4.5l4 4L9 19H5v-4zM13.5 6.5l4 4' },
		memory: { d: 'M3 8h18v8H3zM7 11v2M11 11v2M15 11v2M6 16v3M18 16v3' },
		drive: { d: 'M4 13l2.5-7.5h11L20 13v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1zM4 13h16M16.5 16h.01M13.5 16h.01' },
		activity: { d: 'M3 12h4l3-8 4 16 3-8h4' },
		network: { d: 'M7 20V4M3.5 7.5L7 4l3.5 3.5M17 4v16M13.5 16.5L17 20l3.5-3.5' },
		message: { d: 'M4.5 4.5h15a1 1 0 0 1 1 1V16a1 1 0 0 1-1 1H9l-4.5 3.5V5.5a1 1 0 0 1 1-1zM8 9h8M8 12.5h5' },
		home: { d: 'M3.5 11L12 4l8.5 7M6 9.5V20h12V9.5M10 20v-5h4v5' },
		gpu: { d: 'M3 7h18v10H3zM7 17v3M17 17v3M7.5 12a2.5 2.5 0 1 0 5 0 2.5 2.5 0 0 0-5 0M15.5 10h2.5M15.5 14h2.5' },
		stop: { d: 'M6.5 6.5h11v11h-11z' },
		copy: { d: 'M8.5 8.5h11v11h-11zM15.5 8.5v-4h-11v11h4' },
		// Faza 44: from Lucide (ISC, https://lucide.dev), one path each, converted
		// by tools/lucide_to_path.py; see THIRD_PARTY_NOTICES.md.
		dashboard: { d: 'M4 3h5a1 1 0 0 1 1 1v7a1 1 0 0 1 -1 1h-5a1 1 0 0 1 -1 -1v-7a1 1 0 0 1 1 -1zM15 3h5a1 1 0 0 1 1 1v3a1 1 0 0 1 -1 1h-5a1 1 0 0 1 -1 -1v-3a1 1 0 0 1 1 -1zM15 12h5a1 1 0 0 1 1 1v7a1 1 0 0 1 -1 1h-5a1 1 0 0 1 -1 -1v-7a1 1 0 0 1 1 -1zM4 16h5a1 1 0 0 1 1 1v3a1 1 0 0 1 -1 1h-5a1 1 0 0 1 -1 -1v-3a1 1 0 0 1 1 -1z' },
		users: { d: 'M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M16 3.128a4 4 0 0 1 0 7.744M22 21v-2a4 4 0 0 0-3-3.87M5 7a4 4 0 1 0 8 0a4 4 0 1 0 -8 0' },
		cpu: { d: 'M12 20v2M12 2v2M17 20v2M17 2v2M2 12h2M2 17h2M2 7h2M20 12h2M20 17h2M20 7h2M7 20v2M7 2v2M6 4h12a2 2 0 0 1 2 2v12a2 2 0 0 1 -2 2h-12a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2zM9 8h6a1 1 0 0 1 1 1v6a1 1 0 0 1 -1 1h-6a1 1 0 0 1 -1 -1v-6a1 1 0 0 1 1 -1z' },
		bell: { d: 'M10.268 21a2 2 0 0 0 3.464 0M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326' },
		bell_off: { d: 'M10.268 21a2 2 0 0 0 3.464 0M17 17H4a1 1 0 0 1-.74-1.673C4.59 13.956 6 12.499 6 8a6 6 0 0 1 .258-1.742M2 2l20 20M8.668 3.01A6 6 0 0 1 18 8c0 2.687.77 4.653 1.707 6.05' },
		tv: { d: 'M17 2l-5 5-5-5M4 7h16a2 2 0 0 1 2 2v11a2 2 0 0 1 -2 2h-16a2 2 0 0 1 -2 -2v-11a2 2 0 0 1 2 -2z' },
		server: { d: 'M4 2h16a2 2 0 0 1 2 2v4a2 2 0 0 1 -2 2h-16a2 2 0 0 1 -2 -2v-4a2 2 0 0 1 2 -2zM4 14h16a2 2 0 0 1 2 2v4a2 2 0 0 1 -2 2h-16a2 2 0 0 1 -2 -2v-4a2 2 0 0 1 2 -2zM6 6L6.01 6M6 18L6.01 18' },
		puzzle: { d: 'M15.39 4.39a1 1 0 0 0 1.68-.474 2.5 2.5 0 1 1 3.014 3.015 1 1 0 0 0-.474 1.68l1.683 1.682a2.414 2.414 0 0 1 0 3.414L19.61 15.39a1 1 0 0 1-1.68-.474 2.5 2.5 0 1 0-3.014 3.015 1 1 0 0 1 .474 1.68l-1.683 1.682a2.414 2.414 0 0 1-3.414 0L8.61 19.61a1 1 0 0 0-1.68.474 2.5 2.5 0 1 1-3.014-3.015 1 1 0 0 0 .474-1.68l-1.683-1.682a2.414 2.414 0 0 1 0-3.414L4.39 8.61a1 1 0 0 1 1.68.474 2.5 2.5 0 1 0 3.014-3.015 1 1 0 0 1-.474-1.68l1.683-1.682a2.414 2.414 0 0 1 3.414 0z' },
		chart_column: { d: 'M3 3v16a2 2 0 0 0 2 2h16M18 17V9M13 17V5M8 17v-3' },
		key_round: { d: 'M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4zM16 7.5a0.5 0.5 0 1 0 1 0a0.5 0.5 0 1 0 -1 0' },
		monitor_smartphone: { d: 'M10 14v4M18 5a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h7M7 18h4M17 9h3a2 2 0 0 1 2 2v8a2 2 0 0 1 -2 2h-3a2 2 0 0 1 -2 -2v-8a2 2 0 0 1 2 -2z' },
		images: { d: 'M22 11l-1.296-1.296a2.4 2.4 0 0 0-3.408 0L11 16M4 8a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2M12 7a1 1 0 1 0 2 0a1 1 0 1 0 -2 0M10 2h10a2 2 0 0 1 2 2v10a2 2 0 0 1 -2 2h-10a2 2 0 0 1 -2 -2v-10a2 2 0 0 1 2 -2z' },
		gamepad: { d: 'M6 11L10 11M8 9L8 13M15 12L15.01 12M18 10L18.01 10M17.32 5H6.68a4 4 0 0 0-3.978 3.59l-.017.152C2.604 9.416 2 14.456 2 16a3 3 0 0 0 3 3c1 0 1.5-.5 2-1l1.414-1.414A2 2 0 0 1 9.828 16h4.344a2 2 0 0 1 1.414.586L17 18c.5.5 1 1 2 1a3 3 0 0 0 3-3c0-1.545-.604-6.584-.685-7.258q-.01-.075-.017-.151A4 4 0 0 0 17.32 5' },
		library: { d: 'M4 3h6a1 1 0 0 1 1 1v16a1 1 0 0 1 -1 1h-6a1 1 0 0 1 -1 -1v-16a1 1 0 0 1 1 -1zM7 3v18M20.4 18.9c.2.5-.1 1.1-.6 1.3l-1.9.7c-.5.2-1.1-.1-1.3-.6L11.1 5.1c-.2-.5.1-1.1.6-1.3l1.9-.7c.5-.2 1.1.1 1.3.6Z' },
		triangle_alert: { d: 'M21.73 18l-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3M12 9v4M12 17h.01' },
		flag: { d: 'M4 22V4a1 1 0 0 1 .4-.8A6 6 0 0 1 8 2c3 0 5 2 7.333 2q2 0 3.067-.8A1 1 0 0 1 20 4v10a1 1 0 0 1-.4.8A6 6 0 0 1 16 16c-3 0-5-2-8-2a6 6 0 0 0-4 1.528' },
		scroll_text: { d: 'M15 12h-5M15 8h-5M19 17V5a2 2 0 0 0-2-2H4M8 21h12a2 2 0 0 0 2-2v-1a1 1 0 0 0-1-1H11a1 1 0 0 0-1 1v1a2 2 0 1 1-4 0V5a2 2 0 1 0-4 0v2a1 1 0 0 0 1 1h3' },
		clapperboard: { d: 'M12.296 3.464l3.02 3.956M20.2 6 3 11l-.9-2.4c-.3-1.1.3-2.2 1.3-2.5l13.5-4c1.1-.3 2.2.3 2.5 1.3zM3 11h18v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM6.18 5.276l3.1 3.899' },
		list_filter: { d: 'M2 5h20M6 12h12M9 19h6' },
		satellite_dish: { d: 'M18 12a6 6 0 0 0-6-6M2.824 10.459a8 8 0 0 0 10.717 10.717c.558-.276.623-1.012.183-1.452l-9.448-9.448c-.44-.44-1.176-.375-1.452.183M22 12A10 10 0 0 0 12 2M9 15l4-4' },
		calendar_range: { d: 'M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2v-14a2 2 0 0 1 2 -2zM16 2v3M3 9h18M8 2v3M17 13h-6M13 17H7M7 13h.01M17 17h.01' },
		calendar_clock: { d: 'M16 2v3M17 15.5v1.7l1 .625M21 8.936V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h3.935M3 9h9.873M8 2v3M12 17a5 5 0 1 0 10 0a5 5 0 1 0 -10 0' },
		gauge: { d: 'M12 14l4-4M3.34 19a10 10 0 1 1 17.32 0' },
		monitor_play: { d: 'M15.033 9.44a.647.647 0 0 1 0 1.12l-4.065 2.352a.645.645 0 0 1-.968-.56V7.648a.645.645 0 0 1 .967-.56zM12 17v4M8 21h8M4 3h16a2 2 0 0 1 2 2v10a2 2 0 0 1 -2 2h-16a2 2 0 0 1 -2 -2v-10a2 2 0 0 1 2 -2z' },
		log_in: { d: 'M10 17l5-5-5-5M15 12H3M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4' },
		sliders: { d: 'M10 5H3M12 19H3M14 3v4M16 17v4M21 12h-9M21 19h-5M21 5h-7M8 10v4M8 12H3' },
		palette: { d: 'M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8zM13 6.5a0.5 0.5 0 1 0 1 0a0.5 0.5 0 1 0 -1 0M17 10.5a0.5 0.5 0 1 0 1 0a0.5 0.5 0 1 0 -1 0M6 12.5a0.5 0.5 0 1 0 1 0a0.5 0.5 0 1 0 -1 0M8 7.5a0.5 0.5 0 1 0 1 0a0.5 0.5 0 1 0 -1 0' },
		megaphone: { d: 'M11 6a13 13 0 0 0 8.4-2.8A1 1 0 0 1 21 4v12a1 1 0 0 1-1.6.8A13 13 0 0 0 11 14H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM6 14a12 12 0 0 0 2.4 7.2 2 2 0 0 0 3.2-2.4A8 8 0 0 1 10 14M8 6v8' },
		list_video: { d: 'M21 5H3M10 12H3M10 19H3M15 12.003a1 1 0 0 1 1.517-.859l4.997 2.997a1 1 0 0 1 0 1.718l-4.997 2.997a1 1 0 0 1-1.517-.86z' },
		audio_lines: { d: 'M2 10v3M6 6v11M10 3v18M14 8v7M18 5v13M22 10v3' },
		shield_check: { d: 'M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1zM9 12l2 2 4-4' },
		share: { d: 'M15 5a3 3 0 1 0 6 0a3 3 0 1 0 -6 0M3 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0M15 19a3 3 0 1 0 6 0a3 3 0 1 0 -6 0M8.59 13.51L15.42 17.49M15.41 6.51L8.59 10.49' },
		wrench: { d: 'M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.106-3.105c.32-.322.863-.22.983.218a6 6 0 0 1-8.259 7.057l-7.91 7.91a1 1 0 0 1-2.999-3l7.91-7.91a6 6 0 0 1 7.057-8.259c.438.12.54.662.219.984z' },
		// Faza 46 (Lucide): file management.
		list_plus: { d: 'M16 5H3M11 12H3M16 19H3M18 9v6M21 12h-6' },
		upload: { d: 'M12 3v12M17 8l-5-5-5 5M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4' },
		file_x: { d: 'M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2zM14 2v5a1 1 0 0 0 1 1h5M14.5 12.5l-5 5M9.5 12.5l5 5' },
		hard_drive: { d: 'M10 16h.01M2.212 11.577a2 2 0 0 0-.212.896V18a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-5.527a2 2 0 0 0-.212-.896L18.55 5.11A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11zM21.946 12.013H2.054M6 16h.01' },
		link: { d: 'M11 6l1.5-1.5a5 5 0 0 1 8.415 3.51A5 5 0 0 1 19.5 11.5L18 13M13 18l-1.5 1.5a5 5 0 0 1-8.415-3.51A5 5 0 0 1 4.5 12.5L6 11M9 15l6-6' },
		clock: { d: 'M2 12a10 10 0 1 0 20 0a10 10 0 1 0 -20 0M12 6v6l4 2' },
		file_search: { d: 'M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2zM14 2v5a1 1 0 0 0 1 1h5M9 14.5a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0M13.3 16.3 15 18' }
	};

	/** Faza 44: every icon there is (tests check the tab bars against it). */
	export const ICON_NAMES = Object.keys(SHAPES) as IconName[];
</script>

<script lang="ts">
	interface Props {
		name: IconName;
		class?: string;
	}

	let { name, class: className = 'size-6' }: Props = $props();
	const shape = $derived(SHAPES[name]);
</script>

<svg
	viewBox="0 0 24 24"
	class={className}
	aria-hidden="true"
	fill={shape.fill ? 'currentColor' : 'none'}
	stroke={shape.fill ? 'none' : 'currentColor'}
	stroke-width="2"
	stroke-linecap="round"
	stroke-linejoin="round"
>
	<path d={shape.d} />
	{#if shape.label}
		<text
			x="12"
			y="15.2"
			text-anchor="middle"
			font-size="7"
			font-weight="700"
			fill="currentColor"
			stroke="none">{shape.label}</text
		>
	{/if}
</svg>
