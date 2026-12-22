// Faza 49 (SEC-003): the session cookie, as the browser side sees it.
//
// `lisek_session` holds the session token and is HttpOnly: the server sets
// it at sign-in (see `lisek-server/src/web_session.rs`) and no script here
// can read it. What scripts may read is `lisek_signed_in`: "1" when somebody
// is signed in. Requests say `Token=cookie` and the server takes the token
// from the cookie, so code that passes "the token" around passes this word.

export const SESSION_COOKIE_NAME = 'lisek_session';
export const SIGNED_IN_COOKIE_NAME = 'lisek_signed_in';

/** Sent instead of the token: "it is in the cookie". */
export const COOKIE_TOKEN = 'cookie';

/**
 * Asks the server to keep the new session's token in the cookie (sign-in,
 * password change) or to take the cookie away (sign-out).
 */
export const COOKIE_SESSION_HEADER = { 'X-Lisek-Session': COOKIE_TOKEN } as const;

/** Mirrors `lisek_auth::SESSION_TTL` on the backend (30 days). */
export const SESSION_COOKIE_MAX_AGE_SECONDS = 60 * 60 * 24 * 30;

/**
 * After signing out, or when the server ended this session. "0" and not
 * just gone: the next page load then removes `lisek_session` as well, even
 * if the server could not be reached to do it (`+layout.server.ts`).
 */
export function clearSessionCookie(): void {
	document.cookie = `${SIGNED_IN_COOKIE_NAME}=0; Path=/; Max-Age=${SESSION_COOKIE_MAX_AGE_SECONDS}; SameSite=Lax`;
}

/**
 * What to send as the token when somebody is signed in, null when nobody
 * is. Browser-only: server-side code uses SvelteKit's `event.cookies`.
 */
export function getSessionCookieClientSide(): string | null {
	return document.cookie.split('; ').includes(`${SIGNED_IN_COOKIE_NAME}=1`) ? COOKIE_TOKEN : null;
}
