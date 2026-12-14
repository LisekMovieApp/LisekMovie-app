/**
 * Faza 38 — names of levels, modes and achievements in the interface.
 * Achievement texts come from the server's list (Polish); icons too.
 */
import { t } from '$lib/i18n';
import type { Achievement } from '../engine/api';

let known: Achievement[] = [];

export function rememberAchievements(list: Achievement[]): void {
	known = list;
}

export const findAchievement = (key: string): Achievement | undefined =>
	known.find((a) => a.key === key);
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
