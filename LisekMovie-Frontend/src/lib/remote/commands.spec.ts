// Faza 43 — remote commands in the web app: each one does what it says on
// what is really playing, and the answer reports the truth.
import { describe, expect, it, vi } from 'vitest';
import { SUPPORTED, handle, parseCommand, type Environment, type RemoteCommand } from './commands';

const ID = '1a2b3c4d-1111-4222-8333-444455556666';

function video(paused = false) {
	return {
		paused,
		currentTime: 100,
		duration: 600,
		pause: vi.fn(function (this: { paused: boolean }) {
			this.paused = true;
		}),
		play: vi.fn(function (this: { paused: boolean }) {
			this.paused = false;
			return Promise.resolve();
		})
	} as unknown as HTMLMediaElement;
}

function env(videos: HTMLMediaElement[] = [], audio = { active: false, playing: false }) {
	const e = {
		videos: () => videos,
		audio: {
			active: () => audio.active,
			playing: () => audio.playing,
			pause: vi.fn(),
			resume: vi.fn(),
			stop: vi.fn(),
			seekBy: vi.fn()
		},
		goHome: vi.fn(),
		leavePlayer: vi.fn(),
		reload: vi.fn(),
		show: vi.fn()
	};
	return e satisfies Environment;
}

const command = (c: string, extra: Partial<RemoteCommand> = {}): RemoteCommand => ({
	type: 'remote_command',
	v: 1,
	id: ID,
	command: c,
	...extra
});

describe('remote commands', () => {
	it('announces every command it handles', () => {
		expect([...SUPPORTED]).toEqual([
			'pause',
			'resume',
			'stop',
			'seek',
			'goto_home',
			'message',
			'reload'
		]);
	});

	it('accepts only well-formed command frames', () => {
		expect(parseCommand({ type: 'remote_command', id: ID, command: 'pause', v: 1 })).not.toBeNull();
		expect(parseCommand({ type: 'library_changed', items: [] })).toBeNull();
		expect(parseCommand({ type: 'remote_command', id: '<script>', command: 'pause' })).toBeNull();
		expect(parseCommand('pause')).toBeNull();
	});

	it('pauses and resumes the video that plays, and says so', () => {
		const v = video();
		const e = env([v]);
		expect(handle(command('pause'), e)).toEqual({
			type: 'remote_ack',
			id: ID,
			ok: true,
			state: 'paused'
		});
		expect(v.pause).toHaveBeenCalled();
		expect(handle(command('resume'), e)).toMatchObject({ ok: true, state: 'playing' });
		expect(v.play).toHaveBeenCalled();
	});

	it('pauses music in the audio player', () => {
		const e = env([], { active: true, playing: true });
		expect(handle(command('pause'), e)).toMatchObject({ ok: true, state: 'paused' });
		expect(e.audio.pause).toHaveBeenCalled();
	});

	it('reports nothing playing instead of pretending', () => {
		expect(handle(command('pause'), env())).toMatchObject({ ok: false, error: 'nothing_playing' });
		expect(handle(command('seek', { seconds: 30 }), env())).toMatchObject({ ok: false });
	});

	it('seeks within the video', () => {
		const v = video();
		handle(command('seek', { seconds: -30 }), env([v]));
		expect(v.currentTime).toBe(70);
		handle(command('seek', { seconds: 10_000 }), env([v]));
		expect(v.currentTime).toBe(600);
	});

	it('sends the user home with a note, and stops leaving the player', () => {
		const v = video();
		const e = env([v]);
		expect(
			handle(command('goto_home', { note: 'Administrator zakończył odtwarzanie.' }), e)
		).toMatchObject({ ok: true, state: 'home' });
		expect(v.pause).toHaveBeenCalled();
		expect(e.goHome).toHaveBeenCalled();
		expect(e.show).toHaveBeenCalledWith(
			expect.objectContaining({ text: 'Administrator zakończył odtwarzanie.' })
		);
		const s = env([video()]);
		expect(handle(command('stop'), s)).toMatchObject({ ok: true, state: 'stopped' });
		expect(s.leavePlayer).toHaveBeenCalled();
	});

	it('shows a message, cut and as plain values', () => {
		const e = env();
		const ack = handle(
			command('message', {
				title: 'T'.repeat(200),
				text: 'x'.repeat(900),
				level: 'warning',
				duration_seconds: 9999,
				pause_video: true
			}),
			e
		);
		expect(ack).toMatchObject({ ok: true, state: 'shown' });
		const shown = e.show.mock.calls[0][0];
		expect(shown.title).toHaveLength(80);
		expect(shown.text).toHaveLength(500);
		expect(shown).toMatchObject({ level: 'warning', seconds: 300, pauseVideo: true });
		expect(handle(command('message', { text: '' }), env())).toMatchObject({ ok: false });
	});

	it('refuses unknown commands and versions', () => {
		expect(handle(command('format_disk'), env())).toMatchObject({
			ok: false,
			error: 'unsupported'
		});
		expect(handle({ ...command('pause'), v: 2 }, env([video()]))).toMatchObject({
			ok: false,
			error: 'unsupported'
		});
	});

	it('reloads on request', () => {
		const e = env();
		expect(handle(command('reload'), e)).toMatchObject({ ok: true });
		expect(e.reload).toHaveBeenCalled();
	});
});
