/**
 * Faza 44: the admin tab bar in one place: address, label key, icon and
 * which counter (if any) sits next to the label. Every tab has its own
 * icon (Icon.svelte, no emoji); `tabs.spec.ts` checks that.
 */
import type { IconName } from '$lib/components/Icon.svelte';

export type AdminBadge = 'errors' | 'reports' | 'files';

export interface AdminTab {
	readonly href: string;
	readonly labelKey: string;
	readonly icon: IconName;
	/** Counters next to the label: new errors (Faza 43), new reports (Faza 42). */
	readonly badges?: readonly AdminBadge[];
}

export const ADMIN_TABS = [
	// Faza 43: the main panel first; /admin opens it.
	{ href: '/admin/dashboard', labelKey: 'dashboard.tab', icon: 'dashboard', badges: ['errors'] },
	{ href: '/admin/users', labelKey: 'admin.tab_users', icon: 'users' },
	{ href: '/admin/plugins', labelKey: 'admin.tab_plugins', icon: 'puzzle' },
	{ href: '/admin/stats', labelKey: 'player.stats', icon: 'chart_column' },
	{ href: '/admin/api', labelKey: 'admin.tab_api', icon: 'key_round' },
	{ href: '/admin/clients', labelKey: 'clients_admin.tab', icon: 'monitor_smartphone' },
	{ href: '/admin/playback', labelKey: 'admin.tab_hardware', icon: 'cpu' },
	{ href: '/admin/trickplay', labelKey: 'trickplay_admin.tab', icon: 'images' },
	{ href: '/admin/notifications', labelKey: 'notifications.title', icon: 'bell' },
	{ href: '/admin/tv', labelKey: 'tv_admin.tab', icon: 'tv' },
	{ href: '/admin/games', labelKey: 'nav.games', icon: 'gamepad' },
	{ href: '/admin/libraries', labelKey: 'admin.tab_libraries', icon: 'library' },
	{ href: '/admin/media/fallback', labelKey: 'admin.tab_fallback', icon: 'triangle_alert', badges: ['files'] },
	{ href: '/admin/reports', labelKey: 'reports_admin.tab', icon: 'flag', badges: ['reports'] },
	{ href: '/admin/logs', labelKey: 'logs.tab', icon: 'scroll_text', badges: ['errors'] }
] as const satisfies readonly AdminTab[];

/** The counters of a tab (none for most). */
export function badgesOf(tab: AdminTab): readonly AdminBadge[] {
	return tab.badges ?? [];
}

/** The TV section's own bar (/admin/tv/**). */
export const TV_TABS = [
	{ href: '/admin/tv', labelKey: 'tv_admin.tab_channels', icon: 'tv' },
	{ href: '/admin/tv/fillers', labelKey: 'tv_admin.tab_fillers', icon: 'megaphone' },
	{ href: '/admin/tv/filters', labelKey: 'tv_admin.tab_filters', icon: 'list_filter' },
	{ href: '/admin/tv/iptv', labelKey: 'tv_admin.tab_iptv', icon: 'satellite_dish' },
	{ href: '/admin/tv/guide', labelKey: 'tv_admin.tab_guide', icon: 'calendar_range' }
] as const satisfies readonly AdminTab[];

/** Statistics sections (`analytics.tabs.*`). */
export const STATS_ICONS = {
	overview: 'gauge',
	content: 'clapperboard',
	users: 'users',
	when: 'calendar_clock',
	devices: 'monitor_play',
	apps: 'monitor_smartphone',
	logins: 'log_in',
	tv: 'tv',
	library: 'library',
	games: 'gamepad',
	server: 'server'
} as const satisfies Record<string, IconName>;

/** The channel studio's sections (`tv_admin.studio.section.*`). */
export const STUDIO_ICONS = {
	general: 'sliders',
	look: 'palette',
	schedules: 'calendar_range',
	ads: 'megaphone',
	program: 'list_video',
	quality: 'audio_lines',
	access: 'shield_check',
	epg: 'share',
	advanced: 'wrench'
} as const satisfies Record<string, IconName>;
