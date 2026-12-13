/**
 * Faza 37 — a random id of this browser, so the server lists it as one
 * device ("Chrome · Windows") however many times it signs in. Not a
 * fingerprint: a UUID made here once and kept in localStorage; clearing
 * site data makes a new one. Empty on the server (SSR) and where storage
 * is blocked.
 */
const KEY = 'lisek.device_id';
const VALID = /^[A-Za-z0-9._:-]{8,64}$/;

export function webDeviceId(): string {
	if (typeof window === 'undefined') return '';
	try {
		const saved = window.localStorage.getItem(KEY);
		if (saved && VALID.test(saved)) return saved;
		const fresh =
			typeof crypto !== 'undefined' && 'randomUUID' in crypto
				? crypto.randomUUID()
				: `w-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
		window.localStorage.setItem(KEY, fresh);
		return fresh;
	} catch {
		return '';
	}
}
