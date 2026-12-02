// Faza 32 — the navigation watchdog.
import { describe, it, expect } from 'vitest';
import { NavigationWatchdog } from './watchdog';

const TO = 'http://x/library/seriale';
const FROM = 'http://x/ebook/1/read/2';

describe('navigation watchdog', () => {
	it('the HAR case: address changed, an error during the swap, no new page', () => {
		const dog = new NavigationWatchdog();
		dog.begin(TO, 0);
		dog.commit();
		dog.error(100);
		expect(dog.check(1000, TO)).toBeNull();
		expect(dog.check(1700, TO)).toBe(TO);
	});

	it('a navigation that finishes is never reported', () => {
		const dog = new NavigationWatchdog();
		dog.begin(TO, 0);
		dog.error(10);
		dog.complete();
		expect(dog.check(60_000, TO)).toBeNull();
	});

	it('a cancelled navigation (address unchanged) is never reported', () => {
		const dog = new NavigationWatchdog();
		dog.begin(TO, 0);
		dog.error(10);
		expect(dog.check(60_000, FROM)).toBeNull();
	});

	it('no new page for the limit counts as stuck', () => {
		const dog = new NavigationWatchdog({ limitMs: 15_000 });
		dog.begin(TO, 0);
		expect(dog.check(14_000, TO)).toBeNull();
		expect(dog.check(15_000, `${TO}#top`)).toBe(TO);
	});

	it('an error before any navigation is ignored', () => {
		const dog = new NavigationWatchdog();
		dog.error(0);
		dog.begin(TO, 10_000);
		expect(dog.check(12_000, TO)).toBeNull();
	});
});
