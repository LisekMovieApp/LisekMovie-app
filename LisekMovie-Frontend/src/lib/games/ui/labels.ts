/**
 * Faza 38 — names of levels, modes and achievements in the interface.
 * Faza 40: the server sends only identifiers and numbers; every text
 * (achievements, cosmetics, errors) comes from the language files by the
 * identifier, so another language is only another file.
 */
import { intlLocale } from '$lib/stats/format';
import { getLocale, hasKey, t } from '$lib/i18n';
import { GameApiError, type Achievement } from '../engine/api';
import { known } from './known.svelte';

export function rememberAchievements(list: Achievement[]): void {
	known.list = list;
}

export const findAchievement = (key: string): Achievement | undefined =>
	known.list.find((a) => a.key === key);
export const achievementIcon = (key: string): string => findAchievement(key)?.icon ?? 'star';

export function levelLabel(game: string, difficulty: string): string {
	const text = t(`games.levels.${difficulty}`);
	return text === `games.levels.${difficulty}` ? difficulty : text;
}

export function modeLabel(game: string, mode: string): string {
	const key = `games.modes.${game.replace('-', '_')}.${mode}`;
	const text = t(key);
	return text === key ? mode : text;
}

export const gameName = (key: string): string => t(`games.names.${key.replace('-', '_')}`);

/** An achievement's name; a secret one not yet earned is "???". */
export function achievementName(key: string, hidden = false): string {
	return hidden ? t('games.achievements.secret_name') : t(`games.ach.${key}.name`);
}

export function achievementDescription(key: string, hidden = false): string {
	return hidden ? t('games.achievements.secret_description') : t(`games.ach.${key}.description`);
}

export const cosmeticName = (key: string): string => t(`games.cosmetics.${key}`);

/** A server error in the player's language, by its code (else `fallbackKey`). */
export function errorText(e: unknown, fallbackKey: string): string {
	if (e instanceof GameApiError && e.code) {
		const key = `games.errors.${e.code}`;
		if (hasKey(getLocale(), key) || hasKey('en', key)) return t(key);
	}
	return t(fallbackKey);
}

export { intlLocale };

export const formatNumber = (n: number): string => new Intl.NumberFormat(intlLocale()).format(n);
export const formatDay = (d: Date): string =>
	new Intl.DateTimeFormat(intlLocale(), { dateStyle: 'medium' }).format(d);
