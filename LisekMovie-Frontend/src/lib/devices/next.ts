/**
 * Faza 37 — where to go after signing in, from `?next=`: only the device
 * code page (with its code), never an arbitrary address (open redirect).
 */
const NEXT = /^\/link(\?code=[A-Za-z0-9-]{1,16})?$/;

export function safeNext(value: string | null | undefined): string | null {
	return value && NEXT.test(value) ? value : null;
}
