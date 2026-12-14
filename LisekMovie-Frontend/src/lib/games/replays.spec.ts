// Faza 38 — the browser plays by the server's rules: every replay in
// `lisek-games/fixtures/replays.json` (made by the Rust simulation) must give
// the same score and length here. If this fails, the two simulations drifted.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { replayFlappy, type FlappyParams } from './flappy/sim';
import { replaySnake, type SnakeParams } from './snake/sim';

interface Case {
	game: string;
	difficulty: string;
	mode?: string;
	params: FlappyParams & SnakeParams;
	extended?: boolean;
	cols?: number;
	rows?: number;
	timed?: boolean;
	seed: number;
	flaps?: number[];
	turns?: [number, number][];
	ticks: number;
	expect: { score: number; ticks: number; crashed?: boolean; over?: boolean };
}

const path = fileURLToPath(
	new URL('../../../../LisekMovie-Backend/lisek-games/fixtures/replays.json', import.meta.url)
);
const cases = JSON.parse(readFileSync(path, 'utf8')) as Case[];

describe('replays shared with the server', () => {
	it('has cases for both games', () => {
		expect(cases.filter((c) => c.game === 'flappy-fox').length).toBeGreaterThan(4);
		expect(cases.filter((c) => c.game === 'dlugi-lis').length).toBeGreaterThan(10);
	});
	for (const c of cases) {
		it(`${c.game} ${c.difficulty} ${c.mode ?? (c.extended ? 'extended' : 'classic')} seed ${c.seed}`, () => {
			if (c.game === 'flappy-fox') {
				const r = replayFlappy(c.params, !!c.extended, c.seed, c.flaps ?? [], c.ticks);
				expect(r).toEqual({
					score: c.expect.score,
					ticks: c.expect.ticks,
					crashed: c.expect.crashed
				});
			} else {
				const r = replaySnake(
					c.params,
					c.cols!,
					c.rows!,
					!!c.timed,
					c.seed,
					c.turns ?? [],
					c.ticks
				);
				expect(r).toEqual({ score: c.expect.score, ticks: c.expect.ticks, over: c.expect.over });
			}
		});
	}
});
