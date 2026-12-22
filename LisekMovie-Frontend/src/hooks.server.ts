// Server-side `fetch('/api/...')` in load functions (`+layout.ts` asks
// /api/status and /api/auth/me while rendering on the server).
//
// In production the web app (adapter-node, `server.js`) and lisek-server
// are separate processes or containers: a relative `/api` URL would come
// back to this Node server, which renders pages, not API responses. With
// `LISEK_API_URL` set (docker-compose sets `http://lisek-server:8080`)
// such requests go straight to the backend instead. Unset (`npm run dev`)
// nothing changes: Vite's proxy serves them.
import type { HandleFetch } from '@sveltejs/kit';
import { env } from '$env/dynamic/private';

export const handleFetch: HandleFetch = async ({ event, request, fetch }) => {
	const api = env.LISEK_API_URL;
	const url = new URL(request.url);
	if (api && url.origin === event.url.origin && url.pathname.startsWith('/api/')) {
		const target = new URL(url.pathname + url.search, api);
		const forwarded = new Request(target, request);
		// The backend decides LAN vs. remote limits by the client address.
		// `server.js` already worked out the caller (Faza 49); the raw
		// connection address is only right without it (`vite preview`).
		forwarded.headers.set(
			'x-forwarded-for',
			event.request.headers.get('x-forwarded-for') ?? event.getClientAddress()
		);
		// Faza 49: the session is in an HttpOnly cookie, which SvelteKit does
		// not send to another address by itself.
		const cookie = event.request.headers.get('cookie');
		if (cookie) forwarded.headers.set('cookie', cookie);
		// SvelteKit adds this page's `Origin` to a request for another address.
		// The backend compares it with the address of the page, which it only
		// knows from here: without it, it took the web app's own question for
		// another site's and refused the session.
		forwarded.headers.set('x-forwarded-host', event.url.host);
		if (env.LISEK_PROXY_SECRET) forwarded.headers.set('x-lisek-proxy-secret', env.LISEK_PROXY_SECRET);
		return fetch(forwarded);
	}
	return fetch(request);
};
