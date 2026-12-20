/**
 * Faza 43 — remote commands from the administrator's panel, carried out by
 * the web app (`RemoteControl.svelte` keeps the socket). Protocol v1
 * (docs/API_KLIENTOW.md, section 8):
 *
 *   server: {"type":"remote_command","v":1,"id":"<uuid>","command":"pause", ...}
 *   app:    {"type":"remote_ack","id":"<uuid>","ok":true,"state":"paused"}
 *
 * The answer says what really happened ("nothing_playing" when there was
 * nothing to pause), so the panel never shows an assumption.
 *
 * - Video: every `<video>` on the page (films, episodes, TV, concerts).
 * - Audio: the app's one audio player (music, audiobooks).
 */

/** What this app announces in its first socket frame. */
export const SUPPORTED = [
	'pause',
	'resume',
	'stop',
	'seek',
	'goto_home',
	'message',
	'reload'
] as const;
export type Supported = (typeof SUPPORTED)[number];

export interface RemoteCommand {
	type: 'remote_command';
	v: number;
	id: string;
	command: string;
	seconds?: number;
	title?: string;
	text?: string;
	level?: 'info' | 'warning';
	duration_seconds?: number;
	pause_video?: boolean;
	note?: string;
}

export interface Ack {
	type: 'remote_ack';
	id: string;
	ok: boolean;
	state?: string;
	error?: string;
}

/** A remote message shown over everything (`RemoteMessage.svelte`). */
export interface RemoteNotice {
	id: string;
	title: string;
	text: string;
	level: 'info' | 'warning';
	/** 0: until the user closes it. */
	seconds: number;
	pauseVideo: boolean;
}

/** What the handler may touch: the page's media, the audio player, navigation. */
export interface Environment {
	videos(): HTMLMediaElement[];
	audio: {
		active(): boolean;
		playing(): boolean;
		pause(): void;
		resume(): void;
		stop(): void;
		seekBy(seconds: number): void;
	};
	goHome(): void;
	leavePlayer(): void;
	reload(): void;
	show(notice: RemoteNotice): void;
}

/** A frame from the socket as a command, or null when it is something else. */
export function parseCommand(data: unknown): RemoteCommand | null {
	if (!data || typeof data !== 'object') return null;
	const d = data as Record<string, unknown>;
	if (d.type !== 'remote_command' || typeof d.id !== 'string' || typeof d.command !== 'string')
		return null;
	if (!/^[0-9a-f-]{36}$/i.test(d.id)) return null;
	return d as unknown as RemoteCommand;
}

const text = (v: unknown, max: number) => (typeof v === 'string' ? v.slice(0, max) : '');

/** Carries out one command; the answer for the server. */
export function handle(command: RemoteCommand, env: Environment): Ack {
	const ack = (ok: boolean, state?: string, error?: string): Ack => ({
		type: 'remote_ack',
		id: command.id,
		ok,
		...(state ? { state } : {}),
		...(error ? { error } : {})
	});
	if (command.v !== 1) return ack(false, undefined, 'unsupported');
	const videos = env.videos();
	const videoPlaying = videos.some((v) => !v.paused);
	switch (command.command) {
		case 'pause': {
			if (videos.length === 0 && !env.audio.active()) return ack(false, 'idle', 'nothing_playing');
			for (const v of videos) v.pause();
			if (env.audio.playing()) env.audio.pause();
			return ack(true, 'paused');
		}
		case 'resume': {
			if (videos.length === 0 && !env.audio.active()) return ack(false, 'idle', 'nothing_playing');
			for (const v of videos) void v.play().catch(() => {});
			if (videos.length === 0) env.audio.resume();
			return ack(true, 'playing');
		}
		case 'stop': {
			if (videos.length === 0 && !env.audio.active()) return ack(false, 'idle', 'nothing_playing');
			for (const v of videos) v.pause();
			if (env.audio.active()) env.audio.stop();
			if (videos.length > 0) env.leavePlayer();
			notice(command, env);
			return ack(true, 'stopped');
		}
		case 'seek': {
			const by = Number(command.seconds);
			if (!Number.isFinite(by) || by === 0) return ack(false, undefined, 'bad_parameters');
			if (videos.length > 0) {
				for (const v of videos)
					v.currentTime = Math.max(0, Math.min(v.duration || Infinity, v.currentTime + by));
				return ack(true, videoPlaying ? 'playing' : 'paused');
			}
			if (env.audio.active()) {
				env.audio.seekBy(by);
				return ack(true, env.audio.playing() ? 'playing' : 'paused');
			}
			return ack(false, 'idle', 'nothing_playing');
		}
		case 'goto_home': {
			for (const v of videos) v.pause();
			if (env.audio.playing()) env.audio.pause();
			env.goHome();
			notice(command, env);
			return ack(true, 'home');
		}
		case 'message': {
			const body = text(command.text, 500);
			if (!body) return ack(false, undefined, 'bad_parameters');
			const seconds = Math.max(
				0,
				Math.min(300, Math.round(Number(command.duration_seconds ?? 10)) || 0)
			);
			env.show({
				id: command.id,
				title: text(command.title, 80),
				text: body,
				level: command.level === 'warning' ? 'warning' : 'info',
				seconds,
				pauseVideo: command.pause_video === true
			});
			return ack(true, 'shown');
		}
		case 'reload': {
			env.reload();
			return ack(true, 'reloading');
		}
		default:
			return ack(false, undefined, 'unsupported');
	}
}

/** "Administrator zakończył odtwarzanie" after stop / back to home. */
function notice(command: RemoteCommand, env: Environment) {
	const note = text(command.note, 120);
	if (note)
		env.show({
			id: command.id,
			title: '',
			text: note,
			level: 'info',
			seconds: 8,
			pauseVideo: false
		});
}
