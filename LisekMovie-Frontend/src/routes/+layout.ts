// Runs before every navigation, on the server during SSR and again on the
// client for client-side navigations. Two independent redirect decisions
// live here, in priority order: (1) has the First-Run Wizard run yet, and
// (2) is this browser signed in — this is the ONE place both are decided,
// so no page needs to duplicate either check, and neither protected content
// nor the wizard/login forms ever flash before a redirect fires, since this
// runs (and can redirect) before any page component renders.
import { redirect } from '@sveltejs/kit';
import type { LayoutLoad } from './$types';
import { COOKIE_TOKEN, buildAuthHeader } from '$lib/auth';
import { DEFAULT_LOCALE, isSupportedLocale, type Locale } from '$lib/i18n';

export interface ServerStatus {
	setup_required: boolean;
	database_connected: boolean;
	/** Faza 49: the wizard needs the code from the server's console. */
	setup_code_required?: boolean;
}

export interface AuthUser {
	id: string;
	username: string;
	is_admin: boolean;
	must_change_password: boolean;
	disabled: boolean;
	ui_language: string;
	email: string | null;
	created_at: string;
	/** Faza 19: `/api/users/{id}/avatar?v=…`, or null without an avatar. */
	avatar_url: string | null;
	/** The server's default (metadata) language. */
	server_language: string;
}

export const load: LayoutLoad = async ({ fetch, url, data }) => {
	let status: ServerStatus | null = null;

	try {
		const response = await fetch('/api/status');
		if (response.ok) {
			status = (await response.json()) as ServerStatus;
		}
	} catch {
		// Backend unreachable — e.g. the frontend dev server is running on
		// its own, with no `cargo run` behind the /api proxy yet. Render
		// normally rather than crashing the whole app on a network error;
		// `status` stays null and neither redirect below fires.
	}

	if (status?.setup_required && url.pathname !== '/setup') {
		redirect(307, '/setup');
	}

	if (status && !status.setup_required && url.pathname === '/setup') {
		redirect(307, '/');
	}

	// The sign-in check only makes sense once setup is done — before that
	// there's no admin account for anyone to be signed in as, and the
	// redirect above has already sent this request to /setup regardless.
	let user: AuthUser | null = null;
	if (status && !status.setup_required) {
		user = await fetchCurrentUser(fetch, data.signedIn);

		// Faza 53: a ticket from an app signs in on its own page.
		if (!user && url.pathname !== '/login' && url.pathname !== '/open-panel') {
			// Faza 37: a device code link survives signing in.
			if (url.pathname === '/link') redirect(307, `/login?next=${encodeURIComponent(url.pathname + url.search)}`);
			redirect(307, '/login');
		}
		if (user?.must_change_password && url.pathname !== '/change-password') {
			redirect(307, '/change-password');
		}
		if (user && url.pathname === '/login') {
			redirect(307, '/');
		}
	}

	// The signed-in account's own saved preference is authoritative once it
	// exists — that's what makes the language choice follow the *account*
	// rather than the browser (a different browser or device with no locale
	// cookie yet still renders correctly once signed in). Before that —
	// /setup after its own language step, and /login right after finishing
	// the wizard, since finishing setup doesn't sign anyone in — the cookie
	// the wizard set is all there is to go on. DEFAULT_LOCALE only applies
	// to a browser that has never chosen a language at all.
	const locale: Locale =
		(user && isSupportedLocale(user.ui_language) ? user.ui_language : null) ??
		data.localeFromCookie ??
		DEFAULT_LOCALE;

	return { status, user, locale };
};

async function fetchCurrentUser(
	fetchFn: typeof fetch,
	signedIn: boolean
): Promise<AuthUser | null> {
	if (!signedIn) return null;

	try {
		const response = await fetchFn('/api/auth/me', { headers: buildAuthHeader(COOKIE_TOKEN) });
		if (!response.ok) {
			// Read, so that SvelteKit hands this very answer to the browser. If
			// the browser asked again and heard "signed in", /login and "/"
			// would send each other back and forth without end.
			await response.text();
			return null;
		}
		return (await response.json()) as AuthUser;
	} catch {
		return null;
	}
}
