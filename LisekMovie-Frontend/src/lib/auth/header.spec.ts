// Faza 37 — the web app introduces itself in the Authorization header.
import { afterEach, describe, expect, it } from 'vitest';
import { buildAuthHeader } from './header';

describe('buildAuthHeader', () => {
	afterEach(() => {
		delete (globalThis as { window?: unknown }).window;
	});

	it('says it is the web app and keeps the token last', () => {
		expect(buildAuthHeader('tok').Authorization).toBe('LisekMovie Client="Web", Token=tok');
	});

	it('adds a stable random id of this browser', () => {
		const store = new Map<string, string>();
		(globalThis as { window?: unknown }).window = {
			localStorage: {
				getItem: (k: string) => store.get(k) ?? null,
				setItem: (k: string, v: string) => store.set(k, v)
			}
		};
		const first = buildAuthHeader('tok').Authorization;
		expect(first).toMatch(/^LisekMovie Client="Web", DeviceId="[A-Za-z0-9._:-]{8,64}", Token=tok$/);
		expect(buildAuthHeader('tok').Authorization).toBe(first);
	});
});
