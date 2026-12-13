/**
 * Faza 37 — how an application, platform, device or sign-in reads in the
 * interface (icons from the project's own set, never emoji).
 */
import { t } from '$lib/i18n';
import type { IconName } from '$lib/components/Icon.svelte';

function named(key: string, fallback: string): string {
	const text = t(key);
	return text === key ? fallback : text;
}

export const APPS = ['web', 'android', 'androidtv', 'desktop', 'ios', 'api', 'unknown'] as const;

export function appIcon(app: string): IconName {
	switch (app) {
		case 'web':
			return 'globe';
		case 'android':
		case 'ios':
			return 'smartphone';
		case 'androidtv':
			return 'tv';
		case 'desktop':
			return 'monitor';
		case 'api':
			return 'code';
		default:
			return 'help';
	}
}

export const appLabel = (app: string) => named(`devices.apps.${app}`, app);
export const platformName = (platform: string) => named(`devices.platforms.${platform}`, platform);
export const loginReason = (reason: string) => named(`devices.reasons.${reason}`, reason);
export const loginMethod = (method: string) => named(`devices.methods.${method}`, method);
export const browserName = (browser: string) =>
	named(`analytics.browsers.${browser}`, browser.charAt(0).toUpperCase() + browser.slice(1));

/** "LisekMovie Android TV", "Nieznany klient (Android?)", "Web". */
export function clientName(app: string, platform: string, guessed = false): string {
	if (app === 'unknown') {
		return platform && platform !== 'unknown'
			? t('devices.unknown_client_guess', { platform: platformName(platform) })
			: t('devices.unknown_client');
	}
	return guessed ? t('devices.guessed', { name: appLabel(app) }) : appLabel(app);
}

interface Named {
	name?: string | null;
	reported_name?: string | null;
	app: string;
	platform: string;
	browser?: string | null;
}

/** The name people see: their own, the reported one, or "Chrome · Windows". */
export function deviceTitle(d: Named): string {
	if (d.name) return d.name;
	if (d.reported_name) return d.reported_name;
	if (d.app === 'web' && d.browser) return `${browserName(d.browser)} · ${platformName(d.platform)}`;
	if (d.app === 'unknown') return t('devices.unknown_device');
	return platformName(d.platform);
}

/** "sieć lokalna" or the shortened address. */
export function placeLabel(ip: string | null | undefined, local: boolean | null | undefined): string {
	if (local) return t('devices.local_network');
	return ip || t('devices.unknown_place');
}
