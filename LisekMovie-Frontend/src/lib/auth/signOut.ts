import { COOKIE_SESSION_HEADER, clearSessionCookie, getSessionCookieClientSide } from './cookie';
import { buildAuthHeader } from './header';

/**
 * Ends this browser's session. Without the server (no network) the browser
 * still forgets it; the session itself then ends with its 30 days.
 */
export async function signOut(): Promise<void> {
	const token = getSessionCookieClientSide();
	try {
		if (token) {
			await fetch('/api/auth/logout', {
				method: 'POST',
				headers: { ...buildAuthHeader(token), ...COOKIE_SESSION_HEADER }
			});
		}
	} catch {
		// See above.
	} finally {
		clearSessionCookie();
	}
}
