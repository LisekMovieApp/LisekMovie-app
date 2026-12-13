// Faza 37 — pure helpers of devices, device codes and the version policy.
import { describe, expect, it } from 'vitest';
import { CODE_ALPHABET, formatCode, normalizeCode } from './code';
import { safeNext } from './next';
import { policyFromRows, rowsFromPolicy } from './policy';
import { appIcon, clientName, deviceTitle, placeLabel } from './labels';
import { methodShares } from '$lib/stats/appStats';

describe('device codes', () => {
	it('accepts what people type: any case, spaces, a dash', () => {
		expect(normalizeCode('acde-fghj')).toBe('ACDEFGHJ');
		expect(normalizeCode(' ACDE FGHJ ')).toBe('ACDEFGHJ');
	});
	it('refuses look-alikes, wrong lengths and other characters', () => {
		expect(CODE_ALPHABET).not.toMatch(/[01OIL5SBZUV]/);
		expect(normalizeCode('ACDE-FGH0')).toBeNull();
		expect(normalizeCode('ACDEFGH')).toBeNull();
		expect(normalizeCode('ACDE-FGHJ-K')).toBeNull();
		expect(normalizeCode('<script>')).toBeNull();
	});
	it('shows the code in two halves', () => {
		expect(formatCode('ACDEFGHJ')).toBe('ACDE-FGHJ');
	});
});

describe('where to go after signing in', () => {
	it('allows only the device code page', () => {
		expect(safeNext('/link')).toBe('/link');
		expect(safeNext('/link?code=ACDE-FGHJ')).toBe('/link?code=ACDE-FGHJ');
		expect(safeNext('https://evil.example/')).toBeNull();
		expect(safeNext('//evil.example/link')).toBeNull();
		expect(safeNext('/admin')).toBeNull();
		expect(safeNext('/link?code=x&next=//evil')).toBeNull();
		expect(safeNext(null)).toBeNull();
	});
});

describe('version policy rows', () => {
	it('round-trips and leaves out empty fields and apps', () => {
		const rows = rowsFromPolicy({ android: { min: '0.3.0', recommended: '0.5.0' } });
		expect(rows.map((r) => r.app)).toEqual(['android', 'androidtv', 'desktop', 'ios', 'web']);
		rows[3].url = '  https://example.com/ios  ';
		expect(policyFromRows(rows)).toEqual({
			android: { min: '0.3.0', recommended: '0.5.0' },
			ios: { url: 'https://example.com/ios' }
		});
		expect(rowsFromPolicy(null).every((r) => !r.min && !r.url)).toBe(true);
	});
});

describe('labels', () => {
	it('uses icons, never emoji', () => {
		expect(appIcon('androidtv')).toBe('tv');
		expect(appIcon('desktop')).toBe('monitor');
		expect(appIcon('web')).toBe('globe');
		expect(appIcon('something-new')).toBe('help');
	});
	it('names unknown clients with a guess when there is one', () => {
		expect(clientName('unknown', 'unknown')).not.toBe('');
		expect(clientName('unknown', 'android')).toMatch(/Android/);
		expect(clientName('androidtv', 'androidtv')).toMatch(/Android TV/);
	});
	it('prefers the owner name, then the reported one', () => {
		expect(
			deviceTitle({
				name: 'Salon',
				reported_name: 'Shield',
				app: 'androidtv',
				platform: 'androidtv'
			})
		).toBe('Salon');
		expect(
			deviceTitle({ name: '', reported_name: 'Shield', app: 'androidtv', platform: 'androidtv' })
		).toBe('Shield');
		expect(deviceTitle({ app: 'web', platform: 'windows', browser: 'firefox' })).toMatch(/Firefox/);
	});
	it('shows the local network instead of an address', () => {
		expect(placeLabel('192.168.1.0', true)).not.toMatch(/192/);
		expect(placeLabel('83.21.4.0', false)).toBe('83.21.4.0');
	});
});

describe('direct play by application', () => {
	it('turns session counts into shares, busiest app first', () => {
		const shares = methodShares([
			{ app: 'ios', method: 'transcode', sessions: 3 },
			{ app: 'ios', method: 'direct_play', sessions: 1 },
			{ app: 'web', method: 'direct_play', sessions: 1 },
			{ app: 'desktop', method: 'remux', sessions: 0 }
		]);
		expect(shares.map((s) => s.app)).toEqual(['ios', 'web']);
		expect(shares[0].transcode).toBeCloseTo(0.75);
		expect(shares[1].direct_play).toBe(1);
	});
});
