import { describe, it, expect } from 'vitest';
import { translate } from './translations';
import { dictionary, isPluralNode, SUPPORTED_LOCALES } from './translations';

/** Keys to their values; a plural-forms object is one value. */
function flatten(node: unknown, prefix = ''): [string, unknown][] {
	if (typeof node !== 'object' || node === null || isPluralNode(node)) return [[prefix, node]];
	return Object.entries(node as Record<string, unknown>).flatMap(([key, value]) =>
		flatten(value, prefix ? `${prefix}.${key}` : key)
	);
}

const placeholders = (v: unknown): string[] =>
	[
		...new Set(
			(isPluralNode(v) ? Object.values(v) : [String(v)]).flatMap((x) =>
				[...x.matchAll(/\{(\w+)\}/g)].map((m) => m[1])
			)
		)
	].sort();

describe('translate', () => {
	it('resolves a nested key for the requested locale', () => {
		expect(translate('pl', 'common.next')).toBe('Dalej');
		expect(translate('en', 'common.next')).toBe('Next');
	});

	it('substitutes {name} placeholders', () => {
		expect(translate('en', 'setup.step_indicator', { current: 2, total: 3 })).toBe('Step 2 of 3');
	});

	it('falls back to the raw key when nothing matches, in any locale', () => {
		expect(translate('en', 'nonexistent.key')).toBe('nonexistent.key');
	});
});

// Faza 40: every language against English (the fallback), the base file and
// the games' file together.
describe('every language', () => {
	const english = new Map(flatten(dictionary('en')));

	it('ships at least English and Polish', () => {
		expect(SUPPORTED_LOCALES).toContain('en');
		expect(SUPPORTED_LOCALES).toContain('pl');
		expect(SUPPORTED_LOCALES[0]).toBe('en');
	});

	for (const locale of SUPPORTED_LOCALES) {
		const entries = flatten(dictionary(locale));
		const own = new Map(entries);

		it(`${locale}: the same keys as English, both ways`, () => {
			expect([...own.keys()].sort()).toEqual([...english.keys()].sort());
		});

		it(`${locale}: no empty texts`, () => {
			// Empty on purpose: a set list with no known source shows no line.
			const allowed = new Set(['concerts.source.none']);
			const empty = entries.filter(([k, v]) =>
				allowed.has(k)
					? false
					: isPluralNode(v)
						? Object.values(v).some((x) => !x.trim())
						: !String(v).trim()
			);
			expect(empty.map(([k]) => k)).toEqual([]);
		});

		it(`${locale}: the same {placeholders} as English`, () => {
			const wrong = entries
				.filter(
					([k, v]) =>
						english.has(k) && placeholders(v).join() !== placeholders(english.get(k)).join()
				)
				.map(([k]) => k);
			expect(wrong).toEqual([]);
		});

		it(`${locale}: plural texts have every form the language needs`, () => {
			const forms = new Intl.PluralRules(locale).resolvedOptions().pluralCategories;
			const missing = entries
				.filter(([, v]) => isPluralNode(v))
				.filter(([, v]) => forms.some((f) => !(f in (v as Record<string, string>))))
				.map(([k]) => k);
			expect(missing).toEqual([]);
		});

		it(`${locale}: has its own name`, () => {
			expect(typeof own.get('language_name')).toBe('string');
		});
	}

	it('plural forms follow the language', () => {
		const pts = (l: string, n: number) => translate(l, 'games.units.points', { count: n });
		expect([1, 2, 5, 22, 25].map((n) => pts('pl', n))).toEqual([
			'1 punkt',
			'2 punkty',
			'5 punktów',
			'22 punkty',
			'25 punktów'
		]);
		expect([1, 2].map((n) => pts('en', n))).toEqual(['1 point', '2 points']);
	});

	it('falls back to English, not Polish, for a missing key', () => {
		expect(translate('xx', 'common.next')).toBe('Next');
	});
});
