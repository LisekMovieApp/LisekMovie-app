/**
 * Faza 47 — what the "new version" banner shows.
 *   waiting — the server does not answer (an update is restarting it):
 *            the page reloads by itself as soon as it is back.
 *   update — a newer version is there and the tab is busy (playing, a game,
 *            unsaved changes): "Odśwież" waits for a click.
 *   failed — reloading did not help (the same file failed again within a
 *            minute): a short explanation, "Odśwież" and the details.
 * The plain "a new version is available" case comes from SvelteKit's
 * `updated` (polling `/_app/version.json`), not from here.
 */
export const staleState = $state<{ mode: 'waiting' | 'update' | 'failed' | null; detail: string; target: string }>({
	mode: null,
	detail: '',
	target: ''
});
