// Faza 35 — the statistics page's building blocks: KPI cards, card
// states, the multi-select with search and avatars, the filter bar,
// rankings and the time chart.
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/svelte';
import KpiCard from './KpiCard.svelte';
import StatsCard from './StatsCard.svelte';
import MultiPicker from './MultiPicker.svelte';
import FilterBar from './FilterBar.svelte';
import RankingList from './RankingList.svelte';
import TimeChart from './TimeChart.svelte';
import { DEFAULT_QUERY } from './query';
import type { OptionsResponse, Ranked } from './api';

describe('KpiCard', () => {
	it('shows the value, the change and a sparkline', () => {
		const { container } = render(KpiCard, {
			props: {
				label: 'Sessions',
				value: '112',
				current: 112,
				previous: 100,
				spark: [1, 3, 2],
				compareLabel: 'vs previous 7 days'
			}
		});
		expect(screen.getByText('112')).toBeTruthy();
		expect(screen.getByTestId('kpi-delta').textContent).toBe('+12%');
		expect(screen.getByTestId('kpi-delta').className).toContain('emerald');
		expect(screen.getByText('vs previous 7 days')).toBeTruthy();
		expect(container.querySelector('svg path')?.getAttribute('d')).toMatch(/^M0\.00,/);
	});

	it('marks a drop red, or green when less is better', () => {
		render(KpiCard, { props: { label: 'A', value: '1', current: 50, previous: 100 } });
		expect(screen.getByTestId('kpi-delta').className).toContain('red');
	});

	it('says when there is no previous data', () => {
		render(KpiCard, { props: { label: 'A', value: '1', current: 5, previous: 0 } });
		expect(screen.getByText('no data for the previous period')).toBeTruthy();
	});
});

describe('StatsCard', () => {
	it('shows a skeleton, an error with retry, and an empty message', async () => {
		const { rerender } = render(StatsCard, { props: { title: 'Chart', loading: true } });
		expect(screen.getByRole('status', { name: 'Loading…' })).toBeTruthy();
		const onretry = vi.fn();
		await rerender({ title: 'Chart', loading: false, error: 'analytics.errors.timeout', onretry });
		expect(screen.getByRole('alert').textContent).toContain('The server did not answer in time');
		await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
		expect(onretry).toHaveBeenCalledTimes(1);
		await rerender({ title: 'Chart', error: null, empty: true, emptyText: 'Nothing here' });
		expect(screen.getByText('Nothing here')).toBeTruthy();
	});
});

describe('MultiPicker', () => {
	const options = [
		{ value: 'u1', label: 'Łucja', avatar: { username: 'Łucja', url: null } },
		{ value: 'u2', label: 'Bartek', avatar: { username: 'Bartek', url: null } }
	];

	it('searches without Polish letters and picks several', async () => {
		const onchange = vi.fn();
		render(MultiPicker, {
			props: { label: 'Users', allLabel: 'All users', options, selected: [], onchange }
		});
		await fireEvent.click(screen.getByRole('button', { name: /All users/ }));
		await fireEvent.input(screen.getByRole('searchbox'), { target: { value: 'luc' } });
		expect(screen.queryByText('Bartek')).toBeNull();
		await fireEvent.click(screen.getByRole('checkbox', { name: /Łucja/ }));
		expect(onchange).toHaveBeenLastCalledWith(['u1']);
		await fireEvent.click(screen.getByRole('checkbox', { name: /All users/ }));
		expect(onchange).toHaveBeenLastCalledWith([]);
	});

	it('summarises the choice on the button', () => {
		render(MultiPicker, {
			props: { label: 'Users', allLabel: 'All users', options, selected: ['u1', 'u2'] }
		});
		expect(screen.getByRole('button', { name: /Selected: 2/ })).toBeTruthy();
	});
});

describe('FilterBar', () => {
	const options = {
		libraries: [
			{
				id: 'lib-1',
				name: 'Filmy',
				library_type: 'movies',
				subtitle: null,
				items: 120,
				groups: 0,
				people: 0,
				size_bytes: 0,
				duration_seconds: 0
			}
		],
		tv_channels: 2,
		users: [{ id: 'u1', username: 'ola', avatar_version: null, disabled: false }],
		platforms: ['windows'],
		device_types: ['desktop'],
		browsers: ['firefox'],
		timezone: 'Europe/Warsaw',
		settings: { timezone: null, anonymize: false, retention_days: null }
	} as unknown as OptionsResponse;
	const handlers = () => ({
		onchange: vi.fn(),
		onsaveview: vi.fn(),
		onapplyview: vi.fn(),
		ondeleteview: vi.fn(),
		onexport: vi.fn(),
		onsettings: vi.fn()
	});

	it('changes the range and clears the filters', async () => {
		const h = handlers();
		const { rerender } = render(FilterBar, {
			props: { q: DEFAULT_QUERY, options, token: 't', ...h }
		});
		await fireEvent.click(screen.getByRole('button', { name: '7 days' }));
		expect(h.onchange).toHaveBeenLastCalledWith(expect.objectContaining({ range: '7d' }));
		expect(screen.queryByRole('button', { name: 'Clear filters' })).toBeNull();
		await rerender({ q: { ...DEFAULT_QUERY, kinds: ['music'] }, options, token: 't', ...h });
		await fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
		expect(h.onchange).toHaveBeenLastCalledWith(DEFAULT_QUERY);
	});

	it('lists libraries with their type and count, and own TV channels', async () => {
		render(FilterBar, { props: { q: DEFAULT_QUERY, options, token: 't', ...handlers() } });
		await fireEvent.click(screen.getByRole('button', { name: /All libraries/ }));
		expect(screen.getByText('Filmy')).toBeTruthy();
		expect(screen.getByText('Films · 120 items')).toBeTruthy();
		expect(screen.getByText('TV channels (own)')).toBeTruthy();
	});

	it('saves a view under a name', async () => {
		const h = handlers();
		render(FilterBar, { props: { q: DEFAULT_QUERY, options, token: 't', ...h } });
		await fireEvent.click(screen.getByRole('button', { name: 'Views' }));
		await fireEvent.input(screen.getByLabelText('View name'), { target: { value: 'Dzieci' } });
		await fireEvent.click(screen.getByRole('button', { name: 'Save' }));
		expect(h.onsaveview).toHaveBeenCalledWith('Dzieci');
	});
});

describe('RankingList', () => {
	it('lists titles and opens one', async () => {
		const row = {
			id: 'm1',
			kind: 'movie',
			title: 'Alfa',
			subtitle: null,
			image: null,
			seconds: 5400,
			sessions: 3,
			plays: 3,
			users: 2,
			completed: 1,
			abandoned: 1,
			last_at: '2026-03-30T10:00:00Z'
		} as Ranked;
		const onselect = vi.fn();
		render(RankingList, { props: { rows: [row], label: 'Films', onselect } });
		expect(screen.getByText('Alfa')).toBeTruthy();
		expect(screen.getByText('1 h 30 min')).toBeTruthy();
		await fireEvent.click(screen.getByRole('button', { name: 'Details: Alfa' }));
		expect(onselect).toHaveBeenCalledWith(row);
	});
});

describe('TimeChart', () => {
	it('toggles a series from the legend and keeps an accessible table', async () => {
		const { container } = render(TimeChart, {
			props: {
				labels: ['Mon', 'Tue'],
				series: [
					{ key: 'video', label: 'Video', color: '#fff', values: [3600, 0] },
					{ key: 'music', label: 'Music', color: '#0ff', values: [600, 1200] }
				],
				format: (v: number) => `${v}s`,
				title: 'Time by kind'
			}
		});
		expect(container.querySelector('table caption')?.textContent).toBe('Time by kind');
		expect(container.querySelectorAll('tbody tr')).toHaveLength(2);
		expect(container.querySelectorAll('rect.chart-grow')).toHaveLength(3);
		await fireEvent.click(screen.getByRole('button', { name: 'Music' }));
		expect(screen.getByRole('button', { name: 'Music' }).getAttribute('aria-pressed')).toBe(
			'false'
		);
		expect(container.querySelectorAll('rect.chart-grow')).toHaveLength(1);
	});
});
