// Client hooks (Faza 17): every error of the app in a browser ends up in
// the server log ([FRONTEND], Admin → Logs) — uncaught errors and rejected
// promises from `installErrorReporting`, errors while loading or rendering
// a page from `handleError`.
//
// Faza 47: a tab older than the server (its files are gone after an
// update) or a click while the update restarts the app is not an error of
// the app: `recoverFromChunkError` waits for the server and opens the
// target address once with a full load. The "new version" banner is
// mounted by the root layout into <body>, outside the page tree, so it
// shows over any page, SvelteKit's bare error page included.

import type { HandleClientError, ClientInit } from '@sveltejs/kit';
import { describeError, installErrorReporting, reportClientError } from '$lib/logs/clientLog';
import { isChunkLoadError, isNetworkError, recoverFromChunkError } from '$lib/app/staleClient';

export const init: ClientInit = () => {
	installErrorReporting(window);
	// Vite's preload of a page's files failed (old files after an update).
	// Not prevented: during a navigation the failure reaches `handleError`,
	// which knows the target address. Anything else recovers here a moment
	// later (a second start is ignored).
	window.addEventListener('vite:preloadError', (event) => {
		const error = (event as Event & { payload?: unknown }).payload ?? event;
		setTimeout(() => void recoverFromChunkError(error, location.href), 1_500);
	});
};

export const handleError: HandleClientError = ({ error, event, status, message }) => {
	if (isChunkLoadError(error) || isNetworkError(error)) {
		void recoverFromChunkError(error, event.url.href);
		return { message };
	}
	// A missing page is not an application error.
	if (status !== 404) {
		const described = describeError(error);
		// SvelteKit gives 500 to every unexpected error of the browser: it is
		// not an HTTP status, so the entry does not say "500".
		reportClientError({
			level: 'error',
			kind: 'handle_error',
			message: `${described.message} (on ${event.route.id ?? event.url.pathname})`,
			stack: described.stack,
			url: event.url.href
		});
	}
	return { message };
};
