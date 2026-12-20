// Faza 44: the admin bar renders an icon in every tab (hidden from screen
// readers, no two alike), the label stays the link's name, and the current
// tab is marked.
import { describe, expect, it, vi } from 'vitest';
import { createRawSnippet, flushSync } from 'svelte';
import { render, screen } from '@testing-library/svelte';
import Layout from './+layout.svelte';
import { page as mockPage } from '$app/state';
import { ADMIN_TABS } from '$lib/admin/tabs';
import { t } from '$lib/i18n';

vi.mock('$app/state', async () => {
	const { createMockPageState } = await import('$lib/testing/mockPageState.svelte');
	const { page } = createMockPageState({});
	return { page };
});

vi.mock('$app/paths', () => ({ resolve: (route: string) => route, base: '', assets: '' }));

const children = createRawSnippet(() => ({ render: () => '<p>strona</p>' }));

describe('admin tab bar', () => {
	it('shows an icon and the label in every tab', () => {
		mockPage.url.pathname = '/admin/plugins';
		flushSync();
		render(Layout, { children });
		const links = screen.getAllByRole('link');
		expect(links).toHaveLength(ADMIN_TABS.length);
		const icons = new Set<string>();
		for (const [i, link] of links.entries()) {
			const tab = ADMIN_TABS[i];
			expect(link.getAttribute('href')).toBe(tab.href);
			const svg = link.querySelector('svg');
			expect(svg, tab.href).not.toBeNull();
			expect(svg!.getAttribute('aria-hidden')).toBe('true');
			icons.add(svg!.querySelector('path')!.getAttribute('d')!);
			// The label is the link's name (the icon adds no text).
			expect(link.textContent!.trim()).toBe(t(tab.labelKey));
		}
		expect(icons.size).toBe(ADMIN_TABS.length);
	});

	it('marks the current tab and shows its label also on phones', () => {
		mockPage.url.pathname = '/admin/tv/guide';
		flushSync();
		render(Layout, { children });
		const current = screen.getByRole('link', { current: 'page' });
		expect(current.getAttribute('href')).toBe('/admin/tv');
		expect(current.querySelector('[data-tab-label] > span')!.className).toBe('');
		const other = screen.getByRole('link', { name: t('admin.tab_users') });
		expect(other.querySelector('[data-tab-label] > span')!.className).toContain('sr-only');
		expect(other.getAttribute('title')).toBe(t('admin.tab_users'));
	});
});
