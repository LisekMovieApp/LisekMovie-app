import { afterEach, describe, expect, it, vi } from 'vitest';
import { inApp, markInApp, ticketIn, useTicket } from './ticket';

const TICKET = 'abcDEF123-_abcDEF123-_abcDEF123-_abcDEF1234';
const answer = (status: number, body: unknown) => vi.fn(async () => new Response(JSON.stringify(body), { status }));

afterEach(() => {
	vi.unstubAllGlobals();
	sessionStorage.clear();
	localStorage.clear();
});

describe('the ticket to the panel', () => {
	it('is read only from a proper address', () => {
		expect(ticketIn(`#${TICKET}`)).toBe(TICKET);
		for (const bad of ['', '#', '#short', `#${TICKET}/../x`, `#${'a'.repeat(129)}`]) expect(ticketIn(bad)).toBeNull();
	});

	it('becomes a cookie, for this browser as a device of its own', async () => {
		const fetch = answer(200, { token: 'cookie' });
		vi.stubGlobal('fetch', fetch);
		expect(await useTicket(TICKET, false)).toBe('ok');
		const [url, init] = fetch.mock.calls[0] as unknown as [string, RequestInit];
		expect(url).toBe('/api/auth/device/token');
		expect(url).not.toContain(TICKET);
		expect(init.headers).toMatchObject({ 'X-Lisek-Session': 'cookie', 'X-Lisek-Client': 'Web', 'X-Lisek-Device-Id': expect.any(String) });
		expect(JSON.parse(String(init.body))).toEqual({ device_code: TICKET, refresh: false });
	});

	it("inside an app leaves the device to the server: it is the app's", async () => {
		const fetch = answer(200, { token: 'cookie' });
		vi.stubGlobal('fetch', fetch);
		await useTicket(TICKET, true);
		const headers = (fetch.mock.calls[0] as unknown as [string, RequestInit])[1].headers as Record<string, string>;
		expect(Object.keys(headers).filter((h) => /client|device/i.test(h))).toEqual([]);
	});

	it('says what went wrong', async () => {
		vi.stubGlobal('fetch', answer(400, { error_code: 'expired_token' }));
		expect(await useTicket(TICKET, false)).toBe('expired');
		vi.stubGlobal('fetch', answer(403, { error_code: 'device_blocked' }));
		expect(await useTicket(TICKET, false)).toBe('device_blocked');
		vi.stubGlobal('fetch', answer(200, { token: 'a-real-token' }));
		expect(await useTicket(TICKET, false)).toBe('wrong_host');
		vi.stubGlobal('fetch', vi.fn(() => Promise.reject(new TypeError('offline'))));
		expect(await useTicket(TICKET, false)).toBe('network_error');
	});

	it('remembers for this window that it is inside an app', () => {
		expect(inApp()).toBe(false);
		markInApp();
		expect(inApp()).toBe(true);
	});
});
