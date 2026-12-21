/// <reference no-default-lib="true"/>
/// <reference lib="esnext" />
/// <reference lib="webworker" />
/// <reference types="@sveltejs/kit" />

// LisekMovie's one service worker (Faza 6, PWA). SvelteKit builds and
// registers it at `/service-worker.js`, scope `/`.
//
// - App shell: the built JS/CSS chunks and the static files (icons,
//   manifest, offline page) are cached at install, per deployed version,
//   and served cache-first — the app opens fast and a new version replaces
//   the whole set at once.
// - Pages: always from the network (they carry the signed-in account's
//   data). Without a connection the offline page is shown instead.
// - `/api/*` is never touched: authentication headers, video streams with
//   Range requests, HLS segments and WebSocket upgrades go straight to the
//   server, exactly as without a service worker.
// - Notifications: a click on a "new in your library" notification opens
//   that title. This replaces the older `notifications-worker.js` (same
//   scope); that file stays in `static/` for browsers still running it
//   until this worker takes over their registration.
// - Faza 47: the shell of the previous version stays cached next to the
//   new one, and a hashed file of any kept version is served from it: a
//   tab still running the old version (this worker takes over at once)
//   keeps loading its own files. Older sets are deleted.

import { build, files, version } from '$service-worker';

const sw = self as unknown as ServiceWorkerGlobalScope;
const CACHE = `lisek-shell-${version}`;
const OFFLINE = '/offline.html';
const SHELL = [...build, ...files.filter((file) => file !== '/notifications-worker.js')];
const SHELL_SET = new Set(SHELL);
/** Which shell caches are kept: this version's and the one before. */
const KEPT = 'lisek-shell-meta';
const KEEP_VERSIONS = 2;

sw.addEventListener('install', (event) => {
	event.waitUntil(
		caches
			.open(CACHE)
			.then((cache) => cache.addAll(SHELL))
			.then(() => sw.skipWaiting())
	);
});

sw.addEventListener('activate', (event) => {
	event.waitUntil(
		(async () => {
			const meta = await caches.open(KEPT);
			const stored = await meta.match('/versions');
			const order = await (stored?.json() as Promise<string[]> | undefined)?.catch(() => [] as string[]) ?? [];
			const kept = [...(Array.isArray(order) ? order : []).filter((name) => name !== CACHE), CACHE].slice(-KEEP_VERSIONS);
			await meta.put('/versions', new Response(JSON.stringify(kept), { headers: { 'content-type': 'application/json' } }));
			for (const key of await caches.keys()) {
				if (key.startsWith('lisek-shell-') && key !== KEPT && !kept.includes(key)) await caches.delete(key);
			}
			await sw.clients.claim();
		})()
	);
});

sw.addEventListener('fetch', (event) => {
	const request = event.request;
	if (request.method !== 'GET') return;
	const url = new URL(request.url);
	if (url.origin !== sw.location.origin || url.pathname.startsWith('/api/')) return;

	if (SHELL_SET.has(url.pathname)) {
		event.respondWith(
			caches.match(url.pathname).then((cached) => cached ?? fetch(request))
		);
		return;
	}

	// A hashed file of the previous version (an open tab that has not
	// reloaded yet): from its kept cache when there, else the network.
	if (url.pathname.startsWith('/_app/immutable/')) {
		event.respondWith(caches.match(url.pathname).then((cached) => cached ?? fetch(request)));
		return;
	}

	if (request.mode === 'navigate') {
		event.respondWith(
			fetch(request).catch(async () => (await caches.match(OFFLINE)) ?? Response.error())
		);
	}
});

const MEDIA_PATH = /^\/media\/[0-9a-f-]{36}$/i;

sw.addEventListener('notificationclick', (event) => {
	event.notification.close();
	const path = event.notification.data?.url;
	if (typeof path !== 'string' || !MEDIA_PATH.test(path)) return;
	const target = new URL(path, sw.location.origin).href;
	event.waitUntil(
		(async () => {
			const windows = await sw.clients.matchAll({ type: 'window', includeUncontrolled: true });
			const client = windows.find((w) => new URL(w.url).origin === sw.location.origin);
			if (client) {
				await client.navigate(target);
				await client.focus();
			} else {
				await sw.clients.openWindow(target);
			}
		})()
	);
});
