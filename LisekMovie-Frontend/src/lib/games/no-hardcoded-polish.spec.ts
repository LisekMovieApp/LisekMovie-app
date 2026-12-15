// Faza 40: every text a player sees in the games comes from i18n
// (`src/lib/i18n/games/<code>.json`). This test reads the games' source
// files, drops comments, and fails on Polish letters or common Polish
// words left in code — a sign of a text that would not translate.
import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

const ROOT = join(__dirname, '../..');
const DIRS = [
	'lib/games',
	'routes/games',
	'routes/admin/games',
	'lib/stats/sections/GamesSection.svelte'
];

// Files allowed to hold Polish, with the reason.
const EXCEPTIONS: Record<string, string> = {
	'lib/games/no-hardcoded-polish.spec.ts': 'this test'
	// Tests may check Polish texts on purpose (plural forms, the pl locale).
};

const POLISH_LETTERS = /[ąćęłńóśźżĄĆĘŁŃÓŚŹŻ]/;
const POLISH_WORDS =
	/(['"`>])\s*(Gracz|Graj|Zagraj|Wynik|Poziom|Ustawienia|Osiągnięcia|Brak|Wróć|Zapisz|Anuluj|Czas minął|Nowy rekord)\b/;

function files(path: string): string[] {
	const full = join(ROOT, path);
	if (statSync(full).isFile()) return [path];
	return readdirSync(full).flatMap((name) => files(join(path, name)));
}

function stripComments(source: string): string {
	return source
		.replace(/<!--[\s\S]*?-->/g, '')
		.replace(/\/\*[\s\S]*?\*\//g, '')
		.replace(/(^|[^:\\'"`])\/\/.*$/gm, '$1');
}

describe('games: no hard-coded Polish', () => {
	const list = DIRS.flatMap(files).filter(
		(f) => /\.(svelte|ts)$/.test(f) && !/\.(spec|test)\.ts$|\.svelte\.test\.ts$/.test(f)
	);

	it('finds the game files', () => {
		expect(list.length).toBeGreaterThan(20);
	});

	it('has no Polish letters or words outside comments', () => {
		const found: string[] = [];
		for (const file of list) {
			const rel = relative(ROOT, join(ROOT, file));
			if (EXCEPTIONS[rel]) continue;
			stripComments(readFileSync(join(ROOT, file), 'utf8'))
				.split('\n')
				.forEach((line, i) => {
					if (POLISH_LETTERS.test(line) || POLISH_WORDS.test(line)) {
						found.push(`${rel}:${i + 1}: ${line.trim()}`);
					}
				});
		}
		expect(found).toEqual([]);
	});
});
