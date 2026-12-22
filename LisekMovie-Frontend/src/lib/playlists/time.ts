import { t } from '$lib/i18n';

/** "2 h 15 min", "45 min"; at least one minute. */
export function hoursAndMinutes(seconds: number): string {
	const minutes = Math.max(1, Math.round(seconds / 60));
	const hours = Math.floor(minutes / 60);
	return hours > 0
		? t('playlists.hours_minutes', { hours, minutes: minutes % 60 })
		: t('playlists.minutes', { minutes });
}
