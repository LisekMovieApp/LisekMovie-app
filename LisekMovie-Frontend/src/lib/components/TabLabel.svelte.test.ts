// Faza 44: the tab's icon is decorative, the label names the tab, also in
// the compact (icon only) form on phones.
import { describe, expect, it } from 'vitest';
import { render } from '@testing-library/svelte';
import TabLabel from './TabLabel.svelte';

describe('TabLabel', () => {
	it('shows the icon hidden from screen readers and the label as text', () => {
		const { container, getByText } = render(TabLabel, { icon: 'puzzle', label: 'Wtyczki' });
		const svg = container.querySelector('svg')!;
		expect(svg.getAttribute('aria-hidden')).toBe('true');
		expect(svg.querySelector('path')!.getAttribute('d')).toMatch(/^M/);
		expect(getByText('Wtyczki').className).toBe('');
	});

	it('keeps the label for screen readers when compact', () => {
		const { getByText } = render(TabLabel, { icon: 'flag', label: 'Zgłoszenia', compact: true });
		expect(getByText('Zgłoszenia').className).toContain('max-sm:sr-only');
	});
});
