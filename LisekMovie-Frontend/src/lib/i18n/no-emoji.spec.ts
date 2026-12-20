// Faza 36 — no emoji or pictographic symbols in the interface: buttons,
// badges, menus and messages use the Icon component instead. Titles,
// descriptions and channel names come from data and are not scanned;
// typographic signs (→ in prose, ×, –, ·) are fine in translations.
import { describe, expect, it } from 'vitest';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { dictionary } from './translations';

// Faza 40: the whole language (base file and the games' file).
const en = dictionary('en')!;
const pl = dictionary('pl')!;

const root = fileURLToPath(new URL('../../', import.meta.url));

/** Emoji, dingbats (✓ ✕ ★ ♥ ♪), geometric shapes (▶ ● ▸), arrows, variation selectors. */
const IN_MARKUP =
	/[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{25A0}-\u{25FF}\u{2190}-\u{21FF}]|\u{FE0F}/u;
/** In translated prose arrows stay ("Panel → Wtyczki"); pictographs do not. */
const IN_TEXT = /[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{25A0}-\u{25FF}]|\u{FE0F}/u;

/** Exceptions: `file: reason`. */
const ALLOWED: Record<string, string> = {};

function markup(source: string): string {
	return source
		.replace(/<!--[\s\S]*?-->/g, '')
		.replace(/<script[\s\S]*?<\/script>/g, '')
		.replace(/<style[\s\S]*?<\/style>/g, '');
}

function strings(node: unknown, path = ''): [string, string][] {
	if (typeof node === 'string') return [[path, node]];
	if (!node || typeof node !== 'object') return [];
	return Object.entries(node).flatMap(([k, v]) => strings(v, path ? `${path}.${k}` : k));
}

describe('no emoji in the interface', () => {
	it('keeps Svelte markup free of emoji and symbol glyphs', () => {
		const files = readdirSync(root, { recursive: true }).filter(
			(f): f is string => typeof f === 'string' && f.endsWith('.svelte')
		);
		const found: string[] = [];
		for (const file of files) {
			if (ALLOWED[file]) continue;
			markup(readFileSync(join(root, file), 'utf8'))
				.split('\n')
				.forEach((line, i) => {
					const m = IN_MARKUP.exec(line);
					if (m) found.push(`${file}:${i + 1} ${m[0]}`);
				});
		}
		expect(found).toEqual([]);
	});

	// Faza 44: the tab bars' definitions (names, icons) are plain text too.
	it('keeps the admin tab definitions free of emoji', () => {
		const source = readFileSync(join(root, 'lib/admin/tabs.ts'), 'utf8');
		expect(IN_MARKUP.exec(source)).toBeNull();
	});

	it('keeps translations free of emoji', () => {
		const found = [...strings(pl), ...strings(en)]
			.filter(([, text]) => IN_TEXT.test(text))
			.map(([key, text]) => `${key}: ${text}`);
		expect(found).toEqual([]);
	});
});
