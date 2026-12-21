// Faza 43 — the main panel's pure helpers.
import { describe, expect, it } from 'vitest';
import {
	appIcon,
	clock,
	commandAvailable,
	diskLevel,
	doing,
	errorDetails,
	playState,
	progress,
	rate,
	sparkline,
	visibleErrors
} from './format';
import { updateCommands } from './updates';
import type { ErrorGroup, ServerInfo } from './api';

const group = (over: Partial<ErrorGroup>): ErrorGroup => ({
	key: 'k',
	level: 'warn',
	source: 'server',
	target: 'lisek_server',
	code: null,
	noise: false,
	users: [],
	message: 'm',
	count: 1,
	first_at: '2026-12-20T10:00:00Z',
	last_at: '2026-12-20T10:00:00Z',
	fields: {},
	...over
});

describe('dashboard format', () => {
	it('names what a session does, with nulls as "browsing"', () => {
		expect(
			doing({ kind: 'episode', title: 'Pilot', subtitle: 'Serial · S01E01', game_key: null })
		).toEqual({
			key: 'dashboard.online.doing.episode',
			params: { title: 'Pilot', series: 'Serial · S01E01' }
		});
		expect(doing({ kind: null, title: null, subtitle: null, game_key: 'flappy-fox' }).key).toBe(
			'dashboard.online.doing.game'
		);
		expect(doing({ kind: null, title: null, subtitle: null, game_key: null }).key).toBe(
			'dashboard.online.doing.browsing'
		);
		expect(playState({ kind: 'movie', paused: true })).toBe('paused');
		expect(playState({ kind: null, paused: null })).toBe('idle');
	});

	it('icons, progress and clocks', () => {
		expect(appIcon('androidtv', 'android')).toBe('tv');
		expect(appIcon('android', 'android')).toBe('smartphone');
		expect(appIcon('desktop', 'windows')).toBe('monitor');
		expect(appIcon('web', 'linux')).toBe('globe');
		expect(progress(30, 120)).toBe(25);
		expect(progress(null, 120)).toBeNull();
		expect(progress(10, 0)).toBeNull();
		expect(clock(3723)).toBe('1:02:03');
		expect(clock(65)).toBe('1:05');
		expect(rate(1500)).toBe('1.5 kB/s');
		expect(rate(12)).toBe('12 B/s');
	});

	it('greys out what the app cannot do', () => {
		expect(commandAvailable({ connected: true, commands: ['pause'] }, 'pause')).toBe(true);
		expect(commandAvailable({ connected: true, commands: [] }, 'pause')).toBe(false);
		expect(commandAvailable({ connected: false, commands: ['pause'] }, 'pause')).toBe(false);
	});

	it('disk thresholds', () => {
		expect(diskLevel(100, 20)).toBe('ok');
		expect(diskLevel(100, 10)).toBe('warn');
		expect(diskLevel(100, 4)).toBe('critical');
		expect(diskLevel(100, 30, 60, 90)).toBe('warn');
		expect(diskLevel(0, 0)).toBe('ok');
	});

	it('sparkline points stay inside the box', () => {
		expect(sparkline([], 100, 10)).toBe('');
		expect(sparkline([0, 50, 100], 100, 10, 100)).toBe('0,10 50,5 100,0');
		expect(sparkline([200], 100, 10, 100)).toBe('100,0');
	});

	it('error filters, noise and details', () => {
		const groups = [
			group({ key: 'a', level: 'error', source: 'http' }),
			group({ key: 'b', noise: true }),
			group({ key: 'c' })
		];
		const base = {
			hidden: [] as string[],
			showNoise: false,
			level: 'all' as 'all' | 'error' | 'warn',
			source: 'all'
		};
		expect(visibleErrors(groups, base).map((g) => g.key)).toEqual(['a', 'c']);
		expect(visibleErrors(groups, { ...base, showNoise: true }).length).toBe(3);
		expect(visibleErrors(groups, { ...base, hidden: ['a'] }).map((g) => g.key)).toEqual(['c']);
		expect(visibleErrors(groups, { ...base, level: 'error' }).map((g) => g.key)).toEqual(['a']);
		expect(visibleErrors(groups, { ...base, source: 'http' }).map((g) => g.key)).toEqual(['a']);
		expect(
			errorDetails(group({ fields: { request_id: 'abc' } as unknown as ErrorGroup['fields'] }))
		).toContain('request_id: abc');
	});

	it('update commands follow the installation', () => {
		const install = (kind: string, prefix: string | null = null) =>
			({
				kind,
				prefix,
				certainty: 'high',
				evidence: [],
				in_container: false,
				systemd: true,
				dev_dri: false,
				dev_nvidia: false,
				can_restart: true
			}) as unknown as ServerInfo['installation'];
		expect(updateCommands(install('docker'), 'v1.1.0')).toContain(
			'LISEK_GIT_COMMIT=$(git rev-parse HEAD) docker compose up -d --build'
		);
		expect(updateCommands(install('deb'), null)).toContain(
			'sudo apt install --only-upgrade lisekmovie'
		);
		expect(updateCommands(install('release', '/opt/lisekmovie'), null)).toEqual([
			'sudo bash /opt/lisekmovie/update-linux.sh'
		]);
		expect(updateCommands(install('source'), 'v1.1.0')).toContain('git checkout v1.1.0');
		expect(updateCommands(install('unknown'), 'v1.1.0')[0]).toContain('/releases/tag/v1.1.0');
		// Faza 45: a build from source follows its branch.
		const branch = updateCommands(install('source'), { branch: 'main' });
		expect(branch).toContain('git pull --ff-only origin main');
		expect(branch).toContain('(cd LisekMovie-Frontend && npm ci && npm run build)');
		expect(branch.some((l) => l.includes('<tag>'))).toBe(false);
		expect(updateCommands(install('docker'), { branch: 'main' })).toContain('git checkout main');
	});
});
