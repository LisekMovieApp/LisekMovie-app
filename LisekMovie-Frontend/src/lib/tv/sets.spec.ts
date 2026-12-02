// Faza 33 — sets with colours, idents by programme kind, export / import.
import { describe, it, expect } from 'vitest';
import { blankPreset, newSlot, presetFiles, presetTakes, type FillerFile, type FillerFolder, type FillerPreset } from './api';
import { contrast, exportSets, groupSets, importSets, lowContrast, presetColor, presetsFor, simpleIdents, splitIdents, textOn, validHex, withSimpleIdents } from './sets';

const folder = (id: string, path: string): FillerFolder => ({ id, path, enabled: true, scanned_at: null, file_count: 3, last_error: null, category: 'ident', total_ms: 0, problem_count: 0 });
const file = (id: string, folder_id: string, effective_category = 'ident'): FillerFile =>
	({ id, folder_id, path: `/x/${id}.mp4`, duration_ms: 5000, weight: 1, campaign_from: null, campaign_to: null, campaign_days: 127, category: null, category_manual: false, effective_category }) as FillerFile;
const set = (patch: Partial<FillerPreset>): FillerPreset => ({ ...blankPreset(), id: crypto.randomUUID(), name: 'Zestaw', kind: 'ident', ...patch });

describe('the files of a set (as the engine draws them)', () => {
	const folders = [folder('fa', '/tv/identy/film'), folder('fb', '/tv/identy/seriale')];
	const files = [file('a1', 'fa'), file('a2', 'fa'), file('b1', 'fb'), file('ad', 'fa', 'ad')];

	it('a folder with a category: only that folder, only that category (the Faza 33 bug)', () => {
		const film = set({ folder_ids: ['fa'], categories: ['ident'] });
		expect(presetFiles(film, folders, files).map((f) => f.id)).toEqual(['a1', 'a2']);
	});

	it('categories alone take every folder; single files always count', () => {
		expect(presetFiles(set({ categories: ['ident'] }), folders, files).map((f) => f.id)).toEqual(['a1', 'a2', 'b1']);
		expect(presetTakes(set({ folder_ids: ['fb'], file_ids: ['a1'] }), files[0])).toBe(true);
		expect(presetFiles(set({}), folders, files)).toEqual([]);
	});
});

describe('colours', () => {
	it('films blue, series red by default; an own colour wins', () => {
		expect(presetColor(set({ content_kind: 'movie' }))).toBe('#2563EB');
		expect(presetColor(set({ content_kind: 'episode' }))).toBe('#DC2626');
		expect(presetColor(set({ content_kind: 'episode', color: '#16a34a' }))).toBe('#16A34A');
		expect(presetColor(set({ color: 'zielony' }))).not.toBe('zielony');
	});

	it('checks #RRGGBB and the contrast', () => {
		expect(validHex('#12abEF')).toBe(true);
		expect(validHex('#12ab')).toBe(false);
		expect(contrast('#000000', '#FFFFFF')).toBeCloseTo(21, 0);
		expect(lowContrast('#111111')).toBe(true);
		expect(lowContrast('#2563EB')).toBe(false);
		expect(textOn('#FDE047')).toBe('#000000');
		expect(textOn('#1E3A8A')).toBe('#FFFFFF');
	});

	it('groups films, series, concerts, then the rest', () => {
		const groups = groupSets([set({ name: 'B', content_kind: 'all' }), set({ name: 'S', content_kind: 'episode' }), set({ name: 'F', content_kind: 'movie' })]);
		expect(groups.map((g) => g.kind)).toEqual(['movie', 'episode', 'all']);
	});

	it('"before" lists offer the station ident sets too', () => {
		const list = [set({ kind: 'ident', name: 'I' }), set({ kind: 'pre', name: 'P' }), set({ kind: 'post', name: 'X' })];
		expect(presetsFor(list, 'pre').map((p) => p.name)).toEqual(['I', 'P']);
		expect(presetsFor(list, 'post').map((p) => p.name)).toEqual(['X']);
	});
});

describe('idents for films and series', () => {
	const film = set({ name: 'Canal Film', content_kind: 'movie' });
	const series = set({ name: 'Canal Seriale', content_kind: 'episode' });
	const ads = set({ name: 'Zapowiedzi', kind: 'pre', categories: ['promo'], content_kind: 'all' });
	const base = newSlot({ kind: 'library', id: 'lib' });

	it('simple mode: two rules, the shared ident set goes, ads before stay', () => {
		const withIdent = withSimpleIdents({ ...base, pre_filler_id: film.id! }, film.id!, series.id!, [film, series, ads]);
		expect(withIdent.pre_filler_id).toBeNull();
		expect(simpleIdents(withIdent)).toEqual({ movie: film.id, episode: series.id });
		const withAds = withSimpleIdents({ ...base, pre_filler_id: ads.id! }, film.id!, null, [film, series, ads]);
		expect(withAds.pre_filler_id).toBe(ads.id);
		expect(simpleIdents(withAds)).toEqual({ movie: film.id, episode: null });
		// Again: replaced, not added.
		expect(withSimpleIdents(withIdent, series.id!, film.id!, [film, series]).filler_rules).toHaveLength(2);
	});

	it('split in one click: slots with one ident set get the film and series rules', () => {
		const slots = [
			{ ...base, pre_filler_id: film.id! },
			{ ...base, pre_filler_id: ads.id! }
		];
		const out = splitIdents(slots, [film, series, ads]);
		expect(out?.changed).toBe(1);
		expect(simpleIdents(out!.slots[0])).toEqual({ movie: film.id, episode: series.id });
		expect(out!.slots[1].pre_filler_id).toBe(ads.id);
		expect(splitIdents(slots, [film, ads])).toBeNull();
	});
});

describe('export and import of sets', () => {
	const folders = [folder('fa', '/tv/identy/film')];
	it('folders travel by path; only paths registered here are taken', () => {
		const file = exportSets([set({ name: 'Canal Film', folder_ids: ['fa'], color: '#2563EB' })], folders);
		expect(file.sets[0].folders).toEqual(['/tv/identy/film']);
		file.sets.push({ ...file.sets[0], name: 'Obcy', folders: ['/etc/passwd', '../../x'] });
		const { sets, warnings } = importSets(JSON.parse(JSON.stringify(file)), folders, [set({ name: 'canal film' })]);
		expect(sets.map((s) => s.name)).toEqual(['Obcy']);
		expect(sets[0].folder_ids).toEqual([]);
		expect(warnings.map((w) => w.key)).toEqual(['tv_admin.sets.import_taken', 'tv_admin.sets.import_folder_missing', 'tv_admin.sets.import_folder_missing']);
		expect(() => importSets({ format: 'x' }, folders, [])).toThrow();
	});
});
