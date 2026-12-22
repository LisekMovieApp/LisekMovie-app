// Faza 49 (SEC-003): no script of the page ever holds the session token.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { buildAuthHeader, clearSessionCookie, getSessionCookieClientSide, signOut } from '.';
import { load } from '../../routes/+layout.server';

const expire = (name: string) => (document.cookie = `${name}=; Path=/; Max-Age=0`);

afterEach(() => {
	expire('lisek_signed_in');
	expire('lisek_session');
	vi.unstubAllGlobals();
});

describe('the session in the browser', () => {
	it('knows that somebody is signed in, not the token', () => {
		expect(getSessionCookieClientSide()).toBeNull();
		document.cookie = 'lisek_session=secret; Path=/';
		expect(getSessionCookieClientSide()).toBeNull();
		document.cookie = 'lisek_signed_in=1; Path=/';
		expect(getSessionCookieClientSide()).toBe('cookie');
		expect(buildAuthHeader('cookie').Authorization).toMatch(/Token=cookie$/);
		clearSessionCookie();
		expect(getSessionCookieClientSide()).toBeNull();
	});

	it('signs out even without the server', async () => {
		document.cookie = 'lisek_signed_in=1; Path=/';
		const fetch = vi.fn(() => Promise.reject(new TypeError('offline')));
		vi.stubGlobal('fetch', fetch);
		await signOut();
		expect(fetch).toHaveBeenCalledWith(
			'/api/auth/logout',
			expect.objectContaining({ method: 'POST', headers: expect.objectContaining({ 'X-Lisek-Session': 'cookie' }) })
		);
		expect(document.cookie).toContain('lisek_signed_in=0');
	});
});

describe('+layout.server.ts', () => {
	function run(sent: Record<string, string>, proto: string | null = null) {
		const set: [string, string, Record<string, unknown>][] = [];
		const removed: string[] = [];
		const event = {
			cookies: {
				get: (name: string) => sent[name],
				set: (name: string, value: string, options: Record<string, unknown>) => set.push([name, value, options]),
				delete: (name: string) => removed.push(name)
			},
			request: new Request('http://tv.lan/', { headers: proto ? { 'x-forwarded-proto': proto } : {} }),
			url: new URL('http://tv.lan/')
		};
		return { data: load(event as unknown as Parameters<typeof load>[0]), set, removed };
	}

	it('never puts the token into the page', () => {
		const { data, set } = run({ lisek_session: 'secret', lisek_signed_in: '1' });
		expect(data).toMatchObject({ signedIn: true });
		expect(JSON.stringify(data)).not.toContain('secret');
		expect(set).toHaveLength(0);
	});

	it('keeps the session of a cookie from before the update, out of reach of scripts', () => {
		const { data, set } = run({ lisek_session: 'secret' }, 'https');
		expect(data).toMatchObject({ signedIn: true });
		expect(set).toEqual([
			['lisek_session', 'secret', expect.objectContaining({ httpOnly: true, secure: true, sameSite: 'lax', path: '/' })],
			['lisek_signed_in', '1', expect.objectContaining({ httpOnly: false, secure: true })]
		]);
	});

	it('removes the cookie after a sign-out the server did not hear about', () => {
		const { data, removed } = run({ lisek_session: 'secret', lisek_signed_in: '0' });
		expect(data).toMatchObject({ signedIn: false });
		expect(removed).toEqual(['lisek_session']);
		expect(run({}).data).toMatchObject({ signedIn: false });
	});
});
