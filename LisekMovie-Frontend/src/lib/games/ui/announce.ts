/**
 * Faza 38 — a toast and a fanfare for each achievement just unlocked.
 */
import { showToast } from '$lib/toast/toast.svelte';
import { t } from '$lib/i18n';
import type { GameAudio } from '../engine/audio';
import { findAchievement } from './labels';

export function announceAchievements(keys: string[], audio?: GameAudio | null): void {
	keys.forEach((key, i) => {
		const a = findAchievement(key);
		setTimeout(
			() => {
				audio?.play('achievement');
				showToast('success', t('games.achievement_unlocked', { title: a?.title ?? key }));
			},
			600 + i * 900
		);
	});
}
