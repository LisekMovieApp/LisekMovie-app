/**
 * Faza 37 — device user codes as people type them: any case, spaces or
 * a dash, 8 letters from the server's alphabet (no look-alikes).
 */
export const CODE_ALPHABET = 'ACDEFGHJKMNPQRTWXY34679';

export function normalizeCode(typed: string): string | null {
	const code = typed.replace(/[\s-]/g, '').toUpperCase();
	return code.length === 8 && [...code].every((c) => CODE_ALPHABET.includes(c)) ? code : null;
}

export function formatCode(code: string): string {
	return code.length === 8 ? `${code.slice(0, 4)}-${code.slice(4)}` : code;
}
