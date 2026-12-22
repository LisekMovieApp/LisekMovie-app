import { beforeEach, describe, expect, it, vi } from 'vitest';

const env = vi.hoisted(() => ({}) as Record<string, string | undefined>);
vi.mock('$env/dynamic/private', () => ({ env }));

import { handleFetch } from './hooks.server';

/** What the backend is asked while a page of `page` renders on the server. */
async function asked(page: string, path: string, cookie = 'lisek_session=abc') {
	const url = new URL(page);
	const seen: Request[] = [];
	await handleFetch({
		event: { url, request: new Request(page, { headers: { cookie, 'x-forwarded-for': '192.168.1.20' } }), getClientAddress: () => '127.0.0.1' },
		request: new Request(new URL(path, url)),
		fetch: async (request: Request) => {
			seen.push(request);
			return new Response('{}');
		}
	} as unknown as Parameters<typeof handleFetch>[0]);
	return seen[0];
}

describe('handleFetch', () => {
	beforeEach(() => {
		env.LISEK_API_URL = 'http://127.0.0.1:8080';
		env.LISEK_PROXY_SECRET = undefined;
	});

	it('tells the backend the address of the page, not only its own', async () => {
		for (const page of ['https://192.168.1.50:3000/', 'https://lisek.lan/library/1', 'https://filmy.example.pl/']) {
			const request = await asked(page, '/api/auth/me');
			expect(request.url).toBe('http://127.0.0.1:8080/api/auth/me');
			expect(request.headers.get('x-forwarded-host')).toBe(new URL(page).host);
			expect(request.headers.get('cookie')).toBe('lisek_session=abc');
			expect(request.headers.get('x-forwarded-for')).toBe('192.168.1.20');
		}
	});

	it('leaves other addresses alone', async () => {
		const request = await asked('https://lisek.lan/', 'https://example.com/api/x');
		expect(request.url).toBe('https://example.com/api/x');
		expect(request.headers.get('x-forwarded-host')).toBeNull();
	});
});
