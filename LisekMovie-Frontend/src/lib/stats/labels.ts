/**
 * Faza 35 — names of the statistics' keys in the interface language
 * (kinds, platforms, play methods, transcoding reasons…). An unknown key
 * is shown as it is rather than as a missing translation.
 */
import { t } from '$lib/i18n';
import type { Ranked } from './api';
import type { StatsQuery } from './query';

function named(key: string, fallback: string): string {
	const text = t(key);
	return text === key ? fallback : text;
}

export const kindLabel = (kind: string) => named(`analytics.kinds.${kind}`, kind);
export const familyLabel = (family: string) => named(`analytics.families.${family}`, family);
export const categoryLabel = (category: string) =>
	named(`analytics.categories.${category}`, category);
export const platformLabel = (key: string) => named(`stats.platforms.${key}`, key);
export const deviceLabel = (key: string) => named(`stats.devices.${key}`, key);
export const methodLabel = (key: string) => named(`player.modes.${key}`, key);
export const reasonLabel = (key: string) => named(`analytics.reasons.${key}`, key);
export const browserLabel = (key: string) =>
	named(`analytics.browsers.${key}`, key.charAt(0).toUpperCase() + key.slice(1));
export const outcomeLabel = (key: string) => named(`stats.outcomes.${key}`, key);
export const libraryTypeLabel = (type: string) => named(`analytics.library_types.${type}`, type);

/** "vs previous 7 days" / "vs the previous period". */
export function compareLabel(q: StatsQuery): string {
	const days = { today: 1, '7d': 7, '30d': 30, '90d': 90, '365d': 365 }[q.range as string];
	if (days === 1) return t('analytics.vs_yesterday');
	if (days) return t('analytics.vs_days', { days });
	return t('analytics.vs_period');
}

/** The drill-down category of a ranking row without one. */
export function categoryOf(row: Pick<Ranked, 'kind'>): string {
	switch (row.kind) {
		case 'movie':
			return 'movies';
		case 'episode':
			return 'series';
		case 'concert':
			return 'concerts';
		case 'music':
			return 'albums';
		case 'audiobook':
			return 'audiobooks';
		case 'ebook':
			return 'ebooks';
		default:
			return 'channels';
	}
}
