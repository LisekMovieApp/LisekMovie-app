import { afterEach, describe, expect, it, vi } from 'vitest';
import openapi from '../../api/openapi.json';
import { dictionary } from '../../i18n/translations';
import { EVENT_TYPES, NotifyError, SERVICES, clockOf, fetchDeliveries, formOf, formProblem, minuteOf, requestOf, saveTarget, type Target } from './api';

afterEach(() => vi.unstubAllGlobals());

const target: Target = {
	id: 't1', name: 'Kanał', service: 'webhook', enabled: true, address: 'https://ha.example/•••', has_token: false, has_signing_key: true, header_names: ['Authorization'],
	options: { style: 'embed', poster: true, body: { text: '{text}' } }, language: 'pl', events: ['media.added', 'server.health'], administrative: true, libraries: ['a'], max_age_rating: 12,
	block_unrated: true, show_paths: false, window_seconds: 120, list_over: 5, digest_minute: 545, templates: { 'media.added': '{tytuł}' }, failures: 0, paused_at: null, last_ok_at: null,
	last_error_at: null, last_error: null, created_at: '2026-12-25T00:00:00Z'
};

describe('notification targets', () => {
	it('keeps what is saved when nothing new is typed', () => {
		const form = formOf(target, 'en');
		expect(formProblem(form, target)).toBeNull();
		const body = requestOf(form);
		expect(body.secret).toEqual({ url: null, token: null, topic: null, headers: { Authorization: '' } });
		expect(body.digest_minute).toBe(545);
		expect(body.options.body).toEqual({ text: '{text}' });
		expect([body.name, body.language, body.max_age_rating, body.libraries]).toEqual(['Kanał', 'pl', 12, ['a']]);
	});

	it('asks for what a new target needs', () => {
		const form = { ...formOf(null, 'pl'), name: 'Nowy' };
		expect(formProblem(form, null)).toBe('notify.problem.address');
		expect(formProblem({ ...form, name: ' ' }, null)).toBe('notify.problem.name');
		expect(formProblem({ ...form, service: 'telegram' }, null)).toBe('notify.problem.token');
		expect(formProblem({ ...form, service: 'telegram', token: '1:x' }, null)).toBe('notify.problem.chat');
		expect(formProblem({ ...form, service: 'ntfy', url: 'https://ntfy.sh' }, null)).toBe('notify.problem.topic');
		expect(formProblem({ ...form, service: 'webhook', url: 'https://x', body: '{' }, null)).toBe('notify.problem.body');
		expect(formProblem({ ...form, url: 'https://x', events: [] }, null)).toBe('notify.problem.events');
		expect(formProblem(formOf(target, 'pl'), { ...target, service: 'slack' })).toBe('notify.problem.address');
	});

	it('sends only the fields of the chosen service', () => {
		const form = { ...formOf(null, 'pl'), name: 'T', service: 'telegram' as const, url: 'https://zostalo', token: '1:abc', chatId: '-100', threadId: '7', events: ['media.added', 'server.health'], administrative: false };
		const body = requestOf(form);
		expect(body.secret).toEqual({ url: null, token: '1:abc', topic: null, headers: null });
		expect([body.options.chat_id, body.options.thread_id, body.options.body]).toEqual(['-100', 7, null]);
		expect(body.events).toEqual(['media.added']);
	});

	it('reads and writes a clock', () => {
		expect([clockOf(0), clockOf(545), minuteOf('09:05'), minuteOf('24:00'), minuteOf('9:60'), minuteOf('')]).toEqual(['00:00', '09:05', 545, null, null, null]);
	});

	it('shows the words of the server in the language of the panel', async () => {
		const answer = (status: number, body: unknown) => vi.fn().mockResolvedValue({ ok: status < 400, status, json: () => Promise.resolve(body) });
		vi.stubGlobal('fetch', answer(400, { error_code: 'unknown_variable', message: 'Unknown.', message_pl: 'Nieznana.', detail: 'haslo' }));
		const error = await saveTarget('tok', null, requestOf(formOf(target, 'pl'))).catch((e) => e);
		expect(error).toBeInstanceOf(NotifyError);
		expect([error.text('pl'), error.text('en'), error.code]).toEqual(['Nieznana: haslo', 'Unknown: haslo', 'unknown_variable']);
		const ok = answer(200, { deliveries: [], next_cursor: null });
		vi.stubGlobal('fetch', ok);
		await fetchDeliveries('tok', { target: 't1', status: '' });
		expect(ok.mock.calls[0][0]).toBe('/api/admin/notify/deliveries?target=t1');
	});

	it('knows every service and type of event, with names in both languages', () => {
		const paths = Object.keys(openapi.paths);
		expect(paths).toContain('/api/admin/notify/targets/{target_id}/test');
		for (const locale of ['pl', 'en'] as const) {
			const words = (dictionary(locale) as unknown as { notify: { service: Record<string, string>; event: Record<string, Record<string, string>> } }).notify;
			for (const s of SERVICES) expect(words.service[s], s).toBeTruthy();
			for (const e of EVENT_TYPES) {
				const [group, name] = e.split('.');
				expect(words.event[group]?.[name], e).toBeTruthy();
			}
		}
	});
});
