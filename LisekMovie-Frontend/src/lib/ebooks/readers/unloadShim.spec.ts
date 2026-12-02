// Faza 33 — epub.js's `unload` listener goes to `pagehide`.
import { describe, it, expect, vi } from 'vitest';
import { mapUnloadToPagehide } from './unloadShim';

describe('unload shim', () => {
	it('registers unload listeners as pagehide, others unchanged', () => {
		const add = vi.fn();
		const remove = vi.fn();
		const fake = { addEventListener: add, removeEventListener: remove } as unknown as Window;
		mapUnloadToPagehide(fake);
		const listener = () => {};
		fake.addEventListener('unload', listener);
		fake.addEventListener('resize', listener);
		fake.removeEventListener('unload', listener);
		expect(add.mock.calls.map((c) => c[0])).toEqual(['pagehide', 'resize']);
		expect(remove.mock.calls[0][0]).toBe('pagehide');
	});
});
