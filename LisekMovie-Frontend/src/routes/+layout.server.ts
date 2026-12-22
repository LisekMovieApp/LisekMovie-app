// Server-only load — this is the one place allowed to read cookies
// directly (SvelteKit's `cookies` API isn't available to universal
// `+layout.ts` load functions). Says only whether there is a session:
// the token stays in its HttpOnly cookie and never becomes page data
// (Faza 49). `+layout.ts` is what actually calls /api/auth/me and decides
// on a redirect, so the two files together are what "sign-in required"
// means.
//
// Also reads the UI-language cookie the same way, for the same reason: it's
// the only pre-account signal `+layout.ts` has for what language to render
// in (see `$lib/i18n/cookie.ts` and `+layout.ts` for how it's combined with
// a signed-in account's saved `ui_language`).
import type { LayoutServerLoad } from './$types';
import { SESSION_COOKIE_MAX_AGE_SECONDS, SESSION_COOKIE_NAME, SIGNED_IN_COOKIE_NAME } from '$lib/auth';
import { LOCALE_COOKIE_NAME, parseLocaleCookie } from '$lib/i18n';

export const load: LayoutServerLoad = ({ cookies, request, url }) => {
	const session = cookies.get(SESSION_COOKIE_NAME);
	const marker = cookies.get(SIGNED_IN_COOKIE_NAME);
	const proto = request.headers.get('x-forwarded-proto') ?? url.protocol;
	const options = { path: '/', sameSite: 'lax', secure: proto.startsWith('https') } as const;
	let signedIn = Boolean(session);
	if (session && marker === '0') {
		// Signed out here while the server could not be reached.
		cookies.delete(SESSION_COOKIE_NAME, { ...options, httpOnly: true });
		signedIn = false;
	} else if (session && marker !== '1') {
		// A cookie of a version before Faza 49, which scripts could read: the
		// same session goes on, from now on out of their reach.
		const maxAge = SESSION_COOKIE_MAX_AGE_SECONDS;
		cookies.set(SESSION_COOKIE_NAME, session, { ...options, httpOnly: true, maxAge });
		cookies.set(SIGNED_IN_COOKIE_NAME, '1', { ...options, httpOnly: false, maxAge });
	}
	return {
		signedIn,
		localeFromCookie: parseLocaleCookie(cookies.get(LOCALE_COOKIE_NAME))
	};
};
