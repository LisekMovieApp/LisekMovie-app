import { describe, expect, it } from 'vitest';
import { appWithVersion, firstLine, reportAsText, reportsQuery, type Report } from './reports';

const report: Report = {
	id: 'r1',
	created_at: '2026-12-19T08:00:00Z',
	status: 'new',
	category: 'playback',
	username: 'ola',
	app: 'desktop',
	app_version: '0.4.4',
	platform: 'windows x64',
	description: '\n  Czarny ekran\npo 10 minutach',
	has_screenshot: false,
	user_id: 'u1',
	os_version: 'Windows 11',
	device: 'PC',
	language: 'pl',
	screen: 'player',
	media_id: null,
	media_title: null,
	server_version: '1.0.0-beta',
	log: 'WARN stall',
	screenshot_type: null,
	admin_note: null
};

describe('problem report helpers', () => {
	it('filters by status only when one is chosen', () => {
		expect(reportsQuery('all')).toBe('limit=50');
		expect(reportsQuery('new', '2026-12-19T08:00:00Z', 10)).toBe(
			'limit=10&status=new&before=2026-12-19T08%3A00%3A00Z'
		);
	});

	it('shows the first written line', () => {
		expect(firstLine(report.description)).toBe('Czarny ekran');
		expect(firstLine('   ')).toBe('');
	});

	it('joins the app and its version', () => {
		expect(appWithVersion(report)).toBe('desktop 0.4.4');
		expect(appWithVersion({ app: 'unknown', app_version: null })).toBe('');
	});

	it('copies the whole report with its log', () => {
		const text = reportAsText(report);
		expect(text).toContain('User: ola');
		expect(text).toContain('Czarny ekran');
		expect(text.endsWith('WARN stall')).toBe(true);
	});
});
