import { describe, expect, it, vi } from 'vitest';
import { clock, concertDate, fetchConcerts } from './api';

describe('concerts (Faza 28)', () => {
	it('formats dates and set-list times', () => {
		expect(concertDate({ date: '2019-07-14', year: 2019 }, 'pl')).toBe('14 lipca 2019');
		expect(concertDate({ date: null, year: 1986 }, 'pl')).toBe('1986');
		expect(concertDate({ date: null, year: null }, 'pl')).toBe('');
		expect(clock(252.49)).toBe('4:12');
		expect(clock(3723)).toBe('1:02:03');
	});

	it('asks for one artist and an order', async () => {
		const fetchMock = vi.fn(async () => new Response('{"artists":[],"items":[]}', { status: 200 }));
		vi.stubGlobal('fetch', fetchMock);
		await fetchConcerts('t', 'lib 1', 'Łzy', 'artist');
		expect((fetchMock.mock.calls as unknown as [string][])[0][0]).toBe('/api/concerts/lib%201?sort=artist&artist=%C5%81zy');
		vi.unstubAllGlobals();
	});
});
