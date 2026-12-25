import { afterEach, describe, expect, it, vi } from 'vitest';
import { AdminApiError } from './api';
import {
	DEFAULT_LIMITS,
	KEY_SCOPES,
	PRESETS,
	SCOPE_ENDPOINTS,
	broadReasons,
	conflict,
	createApiKey,
	curlExample,
	dayOf,
	deleteApiKey,
	endOfDay,
	expired,
	fetchApiKeys,
	fetchKeyUsage,
	keyErrorKey,
	parseAddresses,
	updateApiKey,
	validKeyName
} from './apiKeys';
import openapi from '../api/openapi.json';

afterEach(() => vi.unstubAllGlobals());

function stubFetch(body: unknown = null, status = 200) {
	const fetchMock = vi.fn().mockResolvedValue({
		ok: status < 400,
		status,
		json: () => Promise.resolve(body),
		clone() {
			return this;
		}
	});
	vi.stubGlobal('fetch', fetchMock);
	return fetchMock;
}

describe('API keys', () => {
	it('lists, creates, changes and revokes keys', async () => {
		const fetchMock = stubFetch([]);
		await fetchApiKeys('tok');
		expect(fetchMock.mock.calls[0][0]).toBe('/api/admin/api-keys');
		await createApiKey('tok', 'Mój Bot');
		expect(fetchMock.mock.calls[1][1].method).toBe('POST');
		expect(JSON.parse(fetchMock.mock.calls[1][1].body)).toEqual({ name: 'Mój Bot', scopes: ['stats'], limits: DEFAULT_LIMITS });
		await updateApiKey('tok', 'k1', 'HA', ['media:recent'], { ...DEFAULT_LIMITS, max_age_rating: 12 });
		expect(fetchMock.mock.calls[2][0]).toBe('/api/admin/api-keys/k1');
		expect(fetchMock.mock.calls[2][1].method).toBe('PUT');
		expect(JSON.parse(fetchMock.mock.calls[2][1].body).limits.max_age_rating).toBe(12);
		await deleteApiKey('tok', 'k1');
		expect(fetchMock.mock.calls[3][1].method).toBe('DELETE');
		await fetchKeyUsage('tok', 'k1', 7);
		expect(fetchMock.mock.calls[4][0]).toBe('/api/admin/api-keys/k1/usage?days=7');
	});

	it('checks names and picks an example that the key can read', () => {
		expect(validKeyName('  Discord ')).toBe(true);
		expect(validKeyName('   ')).toBe(false);
		expect(validKeyName('x'.repeat(101))).toBe(false);
		expect(curlExample('https://lisek.local', 'lsk_abc', ['stats'])).toBe(
			'curl -H "X-Lisek-Api-Key: lsk_abc" "https://lisek.local/api/stats/summary?period=weekly&format=discord"'
		);
		expect(curlExample('', 'k', ['games:read'])).toContain('/api/bot/games/records');
		expect(curlExample('', 'k', ['iptv'])).toBeNull();
	});

	it('knows every scope of the server and its addresses', () => {
		const paths = openapi.paths as unknown as Record<string, { get?: { security?: Record<string, string[]>[] } }>;
		const served = new Set(Object.entries(paths).filter(([p]) => p.startsWith('/api/bot/')).flatMap(([, o]) => (o.get?.security ?? []).flatMap((s) => s.lisek_api_key ?? [])));
		expect([...served].sort()).toEqual(KEY_SCOPES.filter((s) => s !== 'stats' && s !== 'iptv').sort());
		for (const endpoint of Object.values(SCOPE_ENDPOINTS).flat()) {
			expect(Object.keys(paths), endpoint).toContain(endpoint.replace('GET ', '').split('?')[0]);
		}
		for (const scopes of Object.values(PRESETS)) for (const s of scopes) expect(KEY_SCOPES).toContain(s);
	});

	it('reads addresses and days from the form', () => {
		expect(parseAddresses(' 10.0.0.0/8, 192.168.1.5\n\nfd00::/8 ')).toEqual(['10.0.0.0/8', '192.168.1.5', 'fd00::/8']);
		expect(parseAddresses('  \n ')).toBeNull();
		const end = endOfDay('2027-01-31');
		expect(dayOf(end)).toBe('2027-01-31');
		expect(new Date(end!).getHours()).toBe(23);
		expect(endOfDay('')).toBeNull();
		expect(dayOf(null)).toBe('');
		expect(expired({ ...DEFAULT_LIMITS, expires_at: '2020-01-01T00:00:00Z' })).toBe(true);
		expect(expired(DEFAULT_LIMITS)).toBe(false);
	});

	it('refuses scopes that cannot honour a limit and points out broad keys', () => {
		const library = { ...DEFAULT_LIMITS, libraries: ['a'] };
		const age = { ...DEFAULT_LIMITS, max_age_rating: 12 };
		expect(conflict(['iptv'], library)).toBe('api_keys.error.iptv_key_cannot_be_limited');
		expect(conflict(['stats'], library)).toBeNull();
		expect(conflict(['stats'], age)).toBe('api_keys.error.stats_key_cannot_have_age_limit');
		expect(conflict(['media:recent'], age)).toBeNull();
		expect(broadReasons(['media:recent'], DEFAULT_LIMITS)).toEqual([]);
		expect(broadReasons([...KEY_SCOPES], { ...DEFAULT_LIMITS, show_paths: true, show_report_authors: true, rate_limit: null })).toHaveLength(5);
		expect(keyErrorKey(new AdminApiError(400, 'invalid_key_addresses'))).toBe('api_keys.error.invalid_key_addresses');
		expect(keyErrorKey(new AdminApiError(500, 'x'))).toBe('api_keys.error.failed');
	});
});
