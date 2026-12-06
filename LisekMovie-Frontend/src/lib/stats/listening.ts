/**
 * Faza 35 — the audio player tells the server what it plays (for the
 * statistics): on play, every 30 s while playing, on pause and when a
 * track ends or is left. Failures are ignored; listening never depends
 * on it.
 */
import { buildAuthHeader } from '$lib/auth';

export const BEAT_INTERVAL_MS = 30_000;

export interface ListeningBeat {
	trackId: string;
	position: number;
	duration: number;
	playing: boolean;
	ended?: boolean;
}

export function reportListening(
	token: string,
	beat: ListeningBeat,
	keepalive = false
): Promise<void> {
	if (typeof fetch === 'undefined') return Promise.resolve();
	return fetch('/api/activity/heartbeat', {
		method: 'POST',
		keepalive,
		headers: { ...buildAuthHeader(token), 'Content-Type': 'application/json' },
		body: JSON.stringify({
			kind: 'music',
			subject_id: beat.trackId,
			position_seconds: Number.isFinite(beat.position) ? Math.max(0, beat.position) : 0,
			duration_seconds: Number.isFinite(beat.duration) && beat.duration > 0 ? beat.duration : null,
			playing: beat.playing,
			ended: beat.ended ?? false
		})
	}).then(
		() => undefined,
		() => undefined
	);
}
