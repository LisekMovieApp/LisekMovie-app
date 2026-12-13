import { webDeviceId } from './device';

/**
 * Builds the `Authorization` header value the backend's `AuthUser` extractor
 * expects. Used identically from server-side load functions (with the token
 * read via `event.cookies.get`) and client-side fetches (with the token from
 * `getSessionCookieClientSide`) — one function, one header shape, everywhere
 * a request needs to prove who's logged in.
 *
 * Faza 37: it also says this is the web app (`Client="Web"`) and, in the
 * browser, which browser installation (`DeviceId`), so the server's device
 * list and statistics name it. Informational only; the token decides.
 */
export function buildAuthHeader(token: string): Record<string, string> {
	const device = webDeviceId();
	const id = device ? `, DeviceId="${device}"` : '';
	return { Authorization: `LisekMovie Client="Web"${id}, Token=${token}` };
}
