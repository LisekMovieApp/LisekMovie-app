/**
 * Faza 32 — pictures the server answered 404 for (an item without a
 * backdrop yet). Kept for this tab, so a card shown again (back to the
 * library, the next row) goes straight to its plain look instead of asking
 * again and adding another 404 to the console. The server keeps answering
 * 404: "no picture" is the honest answer and the card handles it.
 */
const missing = new Set<string>();

export function isMissing(url: string): boolean {
	return missing.has(url.split('?')[0]);
}

export function markMissing(url: string): void {
	if (missing.size > 2000) missing.clear();
	missing.add(url.split('?')[0]);
}
