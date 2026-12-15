// Static translation dictionaries and the pure lookup/interpolation logic.
// Kept separate from the reactive locale store (`locale.svelte.ts`) so this
// file has no Svelte compiler dependency and stays trivially unit-testable.
//
// Faza 40: languages are found, not listed. Every `<code>.json` next to this
// file is a language (`en.json`, `pl.json`, tomorrow `de.json`), and the
// games' texts live in `games/<code>.json` (merged under the `games` key),
// so a translator adds a language by adding files — no code changes here,
// in the games or on the server. English is the fallback for any key a
// language lacks. See `docs/DODAWANIE_JEZYKA.md`.
//
// Plurals: a value may be an object of CLDR plural forms (`one`, `few`,
// `many`, `other`, …); with a numeric `count` parameter the form comes from
// `Intl.PluralRules` for the language (Polish: one/few/many/other, English:
// one/other). `other` is required and is the fallback.

type Dict = Record<string, unknown>;

const base = import.meta.glob<Dict>('./*.json', { eager: true, import: 'default' });
const games = import.meta.glob<Dict>('./games/*.json', { eager: true, import: 'default' });

const codeOf = (path: string) => path.replace(/^.*\//, '').replace(/\.json$/, '');

const dictionaries: Record<string, Dict> = {};
for (const [path, dict] of Object.entries(base)) {
	dictionaries[codeOf(path)] = { ...dict };
}
for (const [path, dict] of Object.entries(games)) {
	const code = codeOf(path);
	dictionaries[code] = { ...(dictionaries[code] ?? {}), games: dict };
}

export type Locale = string;

export const DEFAULT_LOCALE: Locale = 'en';
/** English first, then the others alphabetically. */
export const SUPPORTED_LOCALES: Locale[] = Object.keys(dictionaries).sort((a, b) =>
	a === DEFAULT_LOCALE ? -1 : b === DEFAULT_LOCALE ? 1 : a.localeCompare(b)
);

const PLURAL_FORMS = new Set(['zero', 'one', 'two', 'few', 'many', 'other']);

/** A value made of plural forms (`{ one, few, many, other }`). */
export function isPluralNode(node: unknown): node is Record<string, string> {
	return (
		typeof node === 'object' &&
		node !== null &&
		'other' in node &&
		Object.keys(node).every((k) => PLURAL_FORMS.has(k)) &&
		Object.values(node).every((v) => typeof v === 'string')
	);
}

function lookup(dictionary: unknown, path: string[]): string | Record<string, string> | undefined {
	let node: unknown = dictionary;
	for (const segment of path) {
		if (typeof node !== 'object' || node === null || !(segment in node)) {
			return undefined;
		}
		node = (node as Record<string, unknown>)[segment];
	}
	return typeof node === 'string' || isPluralNode(node) ? node : undefined;
}

const rulesCache = new Map<string, Intl.PluralRules>();
function pluralForm(locale: Locale, count: number): string {
	let rules = rulesCache.get(locale);
	if (!rules) {
		try {
			rules = new Intl.PluralRules(locale);
		} catch {
			rules = new Intl.PluralRules(DEFAULT_LOCALE);
		}
		rulesCache.set(locale, rules);
	}
	return rules.select(count);
}

const warned = new Set<string>();
function warnMissing(locale: Locale, key: string) {
	const dev = (import.meta as unknown as { env?: { DEV?: boolean } }).env?.DEV;
	if (!dev || locale === DEFAULT_LOCALE || warned.has(`${locale}:${key}`)) return;
	warned.add(`${locale}:${key}`);
	console.warn(`[i18n] "${key}" is missing in ${locale}; showing English.`);
}

// A test-only pseudo-locale: every text 40% longer, to see layouts hold up
// with long languages (German, Russian). Never a selectable language.
let pseudo = false;
export function setPseudo(on: boolean): void {
	pseudo = on;
}
function pseudoOf(text: string): string {
	return `[${text} ${'~'.repeat(Math.ceil(text.length * 0.4))}]`;
}

/**
 * Looks up `key` (dot-separated, e.g. `"setup.step_admin_title"`) in the
 * given locale's dictionary, falling back to `DEFAULT_LOCALE` (English) and
 * then to the raw key itself so a missing translation is visible instead of
 * blank. `params` are substituted as `{name}` placeholders; a numeric
 * `count` also picks the plural form.
 */
export function translate(
	locale: Locale,
	key: string,
	params?: Record<string, string | number>
): string {
	const path = key.split('.');
	let node = lookup(dictionaries[locale], path);
	let lang = locale;
	if (node === undefined) {
		node = lookup(dictionaries[DEFAULT_LOCALE], path);
		lang = DEFAULT_LOCALE;
		if (node !== undefined) warnMissing(locale, key);
	}
	let value: string;
	if (node === undefined) value = key;
	else if (typeof node === 'string') value = node;
	else {
		const count = params?.count;
		value = typeof count === 'number' ? (node[pluralForm(lang, count)] ?? node.other) : node.other;
	}

	if (params) {
		value = Object.entries(params).reduce(
			(text, [name, replacement]) => text.replaceAll(`{${name}}`, String(replacement)),
			value
		);
	}
	return pseudo ? pseudoOf(value) : value;
}

/** Whether a key exists in a language (not counting the English fallback). */
export function hasKey(locale: Locale, key: string): boolean {
	return lookup(dictionaries[locale], key.split('.')) !== undefined;
}

/** A language's own name ("Polski", "English"), from its own file. */
export function languageName(locale: Locale): string {
	const own = lookup(dictionaries[locale], ['language_name']);
	return typeof own === 'string' ? own : locale;
}

/** The raw dictionaries (tests, the missing-keys report). */
export function dictionary(locale: Locale): Dict | undefined {
	return dictionaries[locale];
}

export function isSupportedLocale(value: string): value is Locale {
	return SUPPORTED_LOCALES.includes(value);
}
