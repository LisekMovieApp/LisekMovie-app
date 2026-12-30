/**
 * Faza 53 — the administrator's panel opened from the Desktop, Android or
 * iOS app. The app gets a ticket from the server and opens
 * `/open-panel#<ticket>`; this trades it for this browser's own session
 * cookie (`lisek-server/src/panel_ticket.rs`).
 */
import { COOKIE_SESSION_HEADER, COOKIE_TOKEN } from '$lib/auth';
import { webDeviceId } from '$lib/auth/device';

const IN_APP = 'lisek.in_app';

/** The page runs inside one of the apps (for as long as its window lives). */
export function inApp(): boolean {
	try {
		return typeof sessionStorage !== 'undefined' && sessionStorage.getItem(IN_APP) === '1';
	} catch {
		return false;
	}
}

export function markInApp(): void {
	try {
		sessionStorage.setItem(IN_APP, '1');
	} catch {
		// Without storage the panel is only a little less tidy.
	}
}

/** The ticket in an address's `#` part, or null. */
export function ticketIn(hash: string): string | null {
	const ticket = hash.replace(/^#/, '');
	return /^[A-Za-z0-9_-]{20,128}$/.test(ticket) ? ticket : null;
}

export type Outcome = 'ok' | 'expired' | 'wrong_host' | 'device_blocked' | 'network_error';

/**
 * Signs this browser in with a ticket. Inside an app the session belongs to
 * the app's device, which the server knows; a browser says which one it is.
 */
export async function useTicket(ticket: string, embedded: boolean): Promise<Outcome> {
	const id = embedded ? '' : webDeviceId();
	try {
		const response = await fetch('/api/auth/device/token', {
			method: 'POST',
			headers: {
				'Content-Type': 'application/json',
				...COOKIE_SESSION_HEADER,
				...(embedded ? {} : { 'X-Lisek-Client': 'Web' }),
				...(id ? { 'X-Lisek-Device-Id': id } : {})
			},
			body: JSON.stringify({ device_code: ticket, refresh: false })
		});
		const body = (await response.json().catch(() => null)) as { token?: string; error_code?: string } | null;
		if (!response.ok) return body?.error_code === 'device_blocked' ? 'device_blocked' : 'expired';
		// The server took this page for another site's (see the sign-in page).
		return body?.token === COOKIE_TOKEN ? 'ok' : 'wrong_host';
	} catch {
		return 'network_error';
	}
}
