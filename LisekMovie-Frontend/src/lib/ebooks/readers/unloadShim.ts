/**
 * Faza 33 — epub.js (0.3.93) registers `window.addEventListener("unload")`
 * in its view managers. Chrome no longer allows `unload` and logs
 * "Permissions policy violation: unload is not allowed in this document"
 * on every book. The handler only tidies epub.js up when the page goes, so
 * it is registered for `pagehide` instead, which fires in the same case and
 * is allowed everywhere. Installed once, only for `unload`; nothing in the
 * app itself listens to `unload`.
 */
let installed = false;

export function mapUnloadToPagehide(target: Window = window): void {
	if (installed || typeof target === 'undefined') return;
	installed = true;
	const add = target.addEventListener.bind(target);
	const remove = target.removeEventListener.bind(target);
	target.addEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions) =>
		add(type === 'unload' ? 'pagehide' : type, listener, options)) as Window['addEventListener'];
	target.removeEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: boolean | EventListenerOptions) =>
		remove(type === 'unload' ? 'pagehide' : type, listener, options)) as Window['removeEventListener'];
}
