import { describe, expect, it } from 'vitest';
import type { PlaylistItem } from './api';
import { continueAt, firstPlayable, inOrder, moved, nextAfter, seedOf, shuffled, watchQuery } from './queue';

const item = (id: string, more: Partial<PlaylistItem> = {}): PlaylistItem => ({
	id,
	title: id,
	item_type: 'movie',
	position_seconds: 0,
	watched: false,
	available: true,
	...more
});

describe('a playlist as a queue', () => {
	it('goes on to the next item, over missing files', () => {
		const queue = [item('a'), item('b', { available: false }), item('c')];
		expect(nextAfter(queue, 'a')?.id).toBe('c');
		expect(nextAfter(queue, 'c')).toBeNull();
		expect(nextAfter(queue, 'elsewhere')).toBeNull();
		expect(firstPlayable([item('x', { available: false }), item('y')])?.id).toBe('y');
		expect(firstPlayable([])).toBeNull();
	});

	it('shuffles the same way for the same seed and loses nothing', () => {
		const items = Array.from({ length: 30 }, (_, i) => item(String(i)));
		const ids = (list: PlaylistItem[]) => list.map((i) => i.id);
		const once = inOrder(items, 12345);
		expect(ids(once)).toEqual(ids(inOrder(items, 12345)));
		expect(ids(once)).not.toEqual(ids(items));
		expect(ids(once).sort()).toEqual(ids(items).sort());
		expect(ids(inOrder(items, null))).toEqual(ids(items));
		expect(shuffled([], 1)).toEqual([]);
	});

	it('continues at the first unwatched item, only once started', () => {
		expect(continueAt([item('a'), item('b')])).toBeNull();
		expect(continueAt([item('a', { watched: true }), item('b', { available: false }), item('c')])?.id).toBe('c');
		expect(continueAt([item('a', { position_seconds: 60 }), item('b')])?.id).toBe('a');
		expect(continueAt([item('a', { watched: true })])).toBeNull();
	});

	it('keeps the queue in the address', () => {
		expect(watchQuery('p 1', null)).toBe('?playlist=p%201');
		expect(watchQuery('p', 7)).toBe('?playlist=p&shuffle=7');
		expect([seedOf('7'), seedOf('0'), seedOf('x'), seedOf('-1'), seedOf(null)]).toEqual([7, 0, null, null, null]);
	});

	it('moves an item', () => {
		expect(moved(['a', 'b', 'c'], 0, 2)).toEqual(['b', 'c', 'a']);
		expect(moved(['a', 'b', 'c'], 2, 0)).toEqual(['c', 'a', 'b']);
	});
});
