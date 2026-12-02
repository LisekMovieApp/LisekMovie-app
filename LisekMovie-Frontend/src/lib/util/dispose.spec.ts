// Faza 32 — teardown helpers: nothing they run can throw out of them.
import { describe, it, expect, vi } from 'vitest';
import { createCleanupStack, safeCall, safeDispose } from './dispose';

describe('safe teardown', () => {
	it('a missing method is skipped, a throwing one only warns', () => {
		const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
		expect(() => safeDispose({ cleanup() {} }, 'destroy')).not.toThrow();
		expect(() => safeDispose(null)).not.toThrow();
		expect(() => safeDispose({ destroy: 'not a function' })).not.toThrow();
		expect(() =>
			safeDispose({
				destroy() {
					throw new TypeError('boom');
				}
			})
		).not.toThrow();
		expect(warn).toHaveBeenCalledTimes(1);
		warn.mockRestore();
	});

	it('the first method the object has is the one called', () => {
		const cancel = vi.fn();
		safeDispose({ cancel }, 'destroy', 'cancel');
		expect(cancel).toHaveBeenCalledOnce();
	});

	it('a rejected promise is caught', async () => {
		const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
		safeCall('async', () => Promise.reject(new Error('late')));
		await new Promise((r) => setTimeout(r, 0));
		expect(warn).toHaveBeenCalledOnce();
		warn.mockRestore();
	});

	it('a cleanup stack runs once, newest first, and keeps going after a throw', () => {
		const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
		const order: string[] = [];
		const stack = createCleanupStack();
		stack.add('a', () => order.push('a'));
		stack.add('b', () => {
			order.push('b');
			throw new Error('b');
		});
		const early = stack.add('c', () => order.push('c'));
		early();
		stack.run();
		stack.run();
		expect(order).toEqual(['c', 'b', 'a']);
		stack.add('late', () => order.push('late'));
		expect(order.at(-1)).toBe('late');
		warn.mockRestore();
	});
});
