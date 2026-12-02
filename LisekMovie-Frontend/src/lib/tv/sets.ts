/**
 * Faza 33 — filler sets with colours, and filler rules by programme kind
 * (film, episode, concert). The engine decides what plays (see
 * `lisek_tv::FillerRule`); this module is what the panel needs around it:
 * the colours, the badges, the simple-mode idents, the "split the idents"
 * helper and the JSON export / import of sets.
 */
import type { components } from '$lib/api/schema';
import type { FillerFolder, FillerPreset, SlotInput } from './api';

type Schemas = components['schemas'];
export type FillerRule = Schemas['FillerRule'];
export type AppliesTo = Schemas['AppliesTo'];
export type FillerPosition = Schemas['FillerPosition'];

export const CONTENT_KINDS = ['all', 'movie', 'episode', 'concert'] as const;
export type ContentKindLabel = (typeof CONTENT_KINDS)[number];
export const SLOT_POSITIONS = ['pre', 'mid', 'post', 'tail'] as const;

/** A ready palette; the panel also takes any #RRGGBB. */
export const PALETTE = ['#2563EB', '#DC2626', '#16A34A', '#F59E0B', '#7C3AED', '#0D9488', '#DB2777', '#EA580C', '#64748B', '#CCA04D'] as const;

/** Film blue, series red (the Faza 33 request), concert violet. */
const KIND_COLORS: Record<string, string> = { movie: '#2563EB', episode: '#DC2626', concert: '#7C3AED' };
/** A set without its own colour by its position. */
const POSITION_COLORS: Record<string, string> = { pre: '#8B5CF6', mid: '#EA580C', post: '#F59E0B', tail: '#0D9488', fallback: '#64748B', ident: '#0EA5E9' };

export function validHex(value: string | null | undefined): value is string {
	return typeof value === 'string' && /^#[0-9a-fA-F]{6}$/.test(value.trim());
}

/** The colour a set is shown in. */
export function presetColor(preset: Pick<FillerPreset, 'color' | 'content_kind' | 'kind'> | null | undefined): string {
	if (!preset) return '#525252';
	if (validHex(preset.color)) return preset.color.toUpperCase();
	return KIND_COLORS[preset.content_kind ?? 'all'] ?? POSITION_COLORS[preset.kind] ?? '#525252';
}

function luminance(hex: string): number {
	const [r, g, b] = [1, 3, 5].map((i) => {
		const c = parseInt(hex.slice(i, i + 2), 16) / 255;
		return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
	});
	return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast of two colours (1 to 21). */
export function contrast(a: string, b: string): number {
	const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
	return (hi + 0.05) / (lo + 0.05);
}

/** Too dark to see on the panel's black background (a swatch, a bar). */
export function lowContrast(hex: string, background = '#000000'): boolean {
	return validHex(hex) && contrast(hex, background) < 2;
}

/** Text that reads on a background of this colour. */
export function textOn(hex: string): string {
	return validHex(hex) && luminance(hex) > 0.4 ? '#000000' : '#FFFFFF';
}

/** The sets a list for `kind` offers: "before" and station idents offer both (an ident set is often used before an item). */
export function presetsFor(presets: FillerPreset[], kind: string): FillerPreset[] {
	const pair = kind === 'pre' || kind === 'ident' ? ['pre', 'ident'] : [kind];
	return presets.filter((p) => pair.includes(p.kind)).sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0) || a.name.localeCompare(b.name));
}

/** Sets grouped for the list: film, series, concert, the rest. */
export function groupSets(presets: FillerPreset[]): { kind: ContentKindLabel; sets: FillerPreset[] }[] {
	const order: ContentKindLabel[] = ['movie', 'episode', 'concert', 'all'];
	return order
		.map((kind) => ({ kind, sets: presets.filter((p) => (p.content_kind ?? 'all') === kind).sort((a, b) => (a.sort_order ?? 0) - (b.sort_order ?? 0) || a.name.localeCompare(b.name)) }))
		.filter((g) => g.sets.length > 0);
}

function uuid(): string {
	return typeof crypto !== 'undefined' && 'randomUUID' in crypto ? crypto.randomUUID() : '00000000-0000-4000-8000-' + Math.random().toString(16).slice(2, 14).padEnd(12, '0');
}

export function newRule(position: FillerPosition, applies_to: AppliesTo = 'all', preset: string | null = null): FillerRule {
	return { id: uuid(), position, applies_to, preset, every: 1, chance: 100, from: null, to: null, days: 127 };
}

/** The film / series ident chosen in simple mode for a slot ("before the item"). */
export function simpleIdents(slot: Pick<SlotInput, 'filler_rules'>): { movie: string | null; episode: string | null } {
	const of = (kind: AppliesTo) => (slot.filler_rules ?? []).find((r) => r.position === 'pre' && r.applies_to === kind)?.preset ?? null;
	return { movie: of('movie'), episode: of('episode') };
}

/** True for a set meant for idents (its category or position says so). */
export function isIdentSet(preset: FillerPreset | undefined): boolean {
	return !!preset && (preset.kind === 'ident' || (preset.categories ?? []).includes('ident') || (preset.content_kind ?? 'all') !== 'all');
}

/**
 * Simple mode "Ident dla filmów" / "Ident dla seriali": one rule each
 * before the item. A plain "before" set that is an ident set goes (it would
 * play for both); ads before the item stay as the general set.
 */
export function withSimpleIdents<T extends SlotInput>(slot: T, movie: string | null, episode: string | null, presets: FillerPreset[]): T {
	const keep = (slot.filler_rules ?? []).filter((r) => !(r.position === 'pre' && (r.applies_to === 'movie' || r.applies_to === 'episode')));
	const rules = [...keep];
	if (movie) rules.push(newRule('pre', 'movie', movie));
	if (episode) rules.push(newRule('pre', 'episode', episode));
	const legacy = presets.find((p) => p.id === slot.pre_filler_id);
	const dropLegacy = (movie || episode) && isIdentSet(legacy);
	return { ...slot, filler_rules: rules, pre_filler_id: dropLegacy ? null : slot.pre_filler_id };
}

/**
 * "Rozdziel identy na filmy i seriale": for each slot whose plain "before"
 * set is an ident set, the film and series ident sets as two rules. `null`
 * when there is not one film and one series ident set to use.
 */
export function splitIdents<T extends SlotInput>(slots: T[], presets: FillerPreset[]): { slots: T[]; changed: number } | null {
	const film = presets.find((p) => (p.content_kind ?? 'all') === 'movie' && isIdentSet(p));
	const series = presets.find((p) => (p.content_kind ?? 'all') === 'episode' && isIdentSet(p));
	if (!film?.id || !series?.id) return null;
	let changed = 0;
	const out = slots.map((s) => {
		const legacy = presets.find((p) => p.id === s.pre_filler_id);
		const hasTyped = (s.filler_rules ?? []).some((r) => r.position === 'pre' && r.applies_to !== 'all');
		if (!isIdentSet(legacy) || hasTyped) return s;
		changed++;
		return withSimpleIdents(s, film.id!, series.id!, presets);
	});
	return { slots: out, changed };
}

// ---- Export / import of sets ---------------------------------------------------------

export const SETS_FORMAT = 'lisek-tv-sets';

export interface SetsFile {
	format: typeof SETS_FORMAT;
	version: 1;
	sets: (Omit<FillerPreset, 'id' | 'folder_ids' | 'file_ids'> & { folders: string[] })[];
}

export function exportSets(presets: FillerPreset[], folders: FillerFolder[]): SetsFile {
	return {
		format: SETS_FORMAT,
		version: 1,
		sets: presets.map(({ id: _id, folder_ids, file_ids: _files, ...rest }) => ({
			...rest,
			folders: (folder_ids ?? []).map((f) => folders.find((d) => d.id === f)?.path).filter((p): p is string => !!p)
		}))
	};
}

/**
 * Sets from a file: folders are matched by their exact path to the folders
 * registered here (nothing else is trusted); a missing folder is a warning,
 * a set with a name already taken is skipped. Single files are not carried.
 */
export function importSets(raw: unknown, folders: FillerFolder[], existing: FillerPreset[]): { sets: FillerPreset[]; warnings: { key: string; params: Record<string, string> }[] } {
	const warnings: { key: string; params: Record<string, string> }[] = [];
	const file = raw as Partial<SetsFile> | null;
	if (!file || file.format !== SETS_FORMAT || file.version !== 1 || !Array.isArray(file.sets)) throw new Error('invalid_sets_file');
	const taken = new Set(existing.map((p) => p.name.trim().toLowerCase()));
	const sets: FillerPreset[] = [];
	for (const entry of file.sets.slice(0, 200)) {
		if (!entry || typeof entry.name !== 'string' || !entry.name.trim()) continue;
		if (taken.has(entry.name.trim().toLowerCase())) {
			warnings.push({ key: 'tv_admin.sets.import_taken', params: { name: entry.name } });
			continue;
		}
		const folder_ids: string[] = [];
		for (const path of Array.isArray(entry.folders) ? entry.folders : []) {
			const found = typeof path === 'string' ? folders.find((f) => f.path === path) : undefined;
			if (found) folder_ids.push(found.id);
			else warnings.push({ key: 'tv_admin.sets.import_folder_missing', params: { name: entry.name, path: String(path) } });
		}
		const { folders: _f, ...rest } = entry;
		sets.push({ ...rest, color: validHex(rest.color) ? rest.color : null, folder_ids, file_ids: [] } as FillerPreset);
		taken.add(entry.name.trim().toLowerCase());
	}
	return { sets, warnings };
}
