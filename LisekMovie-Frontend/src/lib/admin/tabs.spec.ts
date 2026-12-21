// Faza 44: every admin tab bar has an icon per tab, from the Icon set,
// no two alike in one bar, and the labels exist in both languages.
import { describe, expect, it } from 'vitest';
import { ICON_NAMES } from '$lib/components/Icon.svelte';
import { dictionary } from '$lib/i18n/translations';
import { SECTIONS } from '$lib/stats/query';
import { ADMIN_TABS, STATS_ICONS, STUDIO_ICONS, TV_TABS, badgesOf } from './tabs';

const en = dictionary('en')!;
const pl = dictionary('pl')!;

function lookup(dict: unknown, key: string): unknown {
	return key.split('.').reduce<unknown>((node, part) => (node && typeof node === 'object' ? (node as Record<string, unknown>)[part] : undefined), dict);
}

const BARS: [string, string[]][] = [
	['admin', ADMIN_TABS.map((t) => t.icon)],
	['tv', TV_TABS.map((t) => t.icon)],
	['stats', Object.values(STATS_ICONS)],
	['studio', Object.values(STUDIO_ICONS)]
];

describe('admin tab icons', () => {
	it.each(BARS)('%s: every icon exists in the set', (_, icons) => {
		for (const icon of icons) expect(ICON_NAMES).toContain(icon);
	});

	it.each(BARS)('%s: no icon is used twice', (_, icons) => {
		expect(new Set(icons).size).toBe(icons.length);
	});

	it('lists the fifteen admin tabs, the panel first', () => {
		expect(ADMIN_TABS).toHaveLength(15);
		expect(ADMIN_TABS[0].href).toBe('/admin/dashboard');
		expect(new Set(ADMIN_TABS.map((t) => t.href)).size).toBe(ADMIN_TABS.length);
	});

	it('keeps the counters on the panel, logs and reports tabs', () => {
		const withBadges = ADMIN_TABS.filter((t) => badgesOf(t).length > 0).map((t) => [t.href, badgesOf(t)]);
		expect(withBadges).toEqual([
			['/admin/dashboard', ['errors']],
			['/admin/media/fallback', ['files']],
			['/admin/reports', ['reports']],
			['/admin/logs', ['errors']]
		]);
	});

	it('has a label in Polish and English for every tab', () => {
		for (const tab of [...ADMIN_TABS, ...TV_TABS]) {
			expect(typeof lookup(pl, tab.labelKey), tab.labelKey).toBe('string');
			expect(typeof lookup(en, tab.labelKey), tab.labelKey).toBe('string');
		}
		for (const section of Object.keys(STATS_ICONS)) expect(typeof lookup(pl, `analytics.tabs.${section}`)).toBe('string');
		for (const section of Object.keys(STUDIO_ICONS)) expect(typeof lookup(en, `tv_admin.studio.section.${section}`)).toBe('string');
	});

	it('covers every statistics section', () => {
		expect(Object.keys(STATS_ICONS).sort()).toEqual([...SECTIONS].sort());
	});
});
