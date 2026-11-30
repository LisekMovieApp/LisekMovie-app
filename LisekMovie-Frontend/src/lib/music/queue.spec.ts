import { describe, expect, it } from 'vitest';
import { currentLine, followMove, moveItem, nextPosition, parseLrc, previousPosition, shuffledOrder } from './queue';

describe('player queue', () => {
	it('shuffles with the current track first and every track once', () => {
		let seed = 1;
		const random = () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646;
		const order = shuffledOrder(10, 4, random);
		expect(order[0]).toBe(4);
		expect([...order].sort((a, b) => a - b)).toEqual([...Array(10).keys()]);
	});

	it('follows repeat off, all and one', () => {
		expect(nextPosition(1, 3, 'off', true)).toBe(2);
		expect(nextPosition(2, 3, 'off', true)).toBeNull();
		expect(nextPosition(2, 3, 'all', true)).toBe(0);
		expect(nextPosition(1, 3, 'one', true)).toBe(1);
		expect(nextPosition(1, 3, 'one', false)).toBe(2);
		expect(previousPosition(0, 3, 'all')).toBe(2);
		expect(previousPosition(0, 3, 'off')).toBe(0);
	});

	it('moves items and keeps the playing index', () => {
		expect(moveItem(['a', 'b', 'c', 'd'], 0, 2)).toEqual(['b', 'c', 'a', 'd']);
		expect(followMove(0, 0, 2)).toBe(2);
		expect(followMove(1, 0, 2)).toBe(0);
		expect(followMove(2, 3, 0)).toBe(3);
		expect(followMove(3, 0, 1)).toBe(3);
	});

	it('parses LRC with several stamps per line', () => {
		const lines = parseLrc('[ar:Kult]\n[00:12.50]Arahja\n[00:05.00][01:00.00]Refren\nbez czasu');
		expect(lines).toEqual([
			{ time: 5, text: 'Refren' },
			{ time: 12.5, text: 'Arahja' },
			{ time: 60, text: 'Refren' }
		]);
		expect(currentLine(lines, 4)).toBe(-1);
		expect(currentLine(lines, 13)).toBe(1);
	});
});
