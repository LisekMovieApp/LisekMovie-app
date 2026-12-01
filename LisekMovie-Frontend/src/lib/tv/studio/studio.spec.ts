import { describe, expect, it } from 'vitest';
import { History, adFields, adLevelOf, axis, diffDraft, presetChanges, shiftTime, type StudioDraft } from './studio.svelte';
import type { SlotInput } from '../api';

describe('channel studio helpers (Faza 30)', () => {
	it('shifts start times across midnight', () => {
		expect(shiftTime('23:30', 45)).toBe('00:15');
		expect(shiftTime('00:10', -30)).toBe('23:40');
		expect(shiftTime('12:00', 0)).toBe('12:00');
	});

	it('undoes and redoes draft changes', () => {
		const h = new History<{ n: number }>();
		h.push({ n: 1 });
		h.push({ n: 2 });
		expect(h.undo({ n: 3 })).toEqual({ n: 2 });
		expect(h.undo({ n: 2 })).toEqual({ n: 1 });
		expect(h.canUndo).toBe(false);
		expect(h.redo({ n: 1 })).toEqual({ n: 2 });
		h.push({ n: 2 });
		expect(h.canRedo).toBe(false);
	});

	it('maps the simple ad levels to entries and back', () => {
		const sets = { post: 'P', mid: 'M' };
		const slot = (extra: Partial<SlotInput>) => ({ ...extra }) as SlotInput;
		expect(adLevelOf([slot(adFields('none', sets))])).toBe('none');
		expect(adLevelOf([slot(adFields('rare', sets))])).toBe('rare');
		expect(adLevelOf([slot(adFields('normal', sets))])).toBe('normal');
		expect(adLevelOf([slot(adFields('many', sets))])).toBe('many');
		expect(adFields('many', sets)).toMatchObject({ post_filler_id: 'P', mid_filler_id: 'M', mid_mode: 'interval', mid_every_minutes: 15 });
	});

	it('lists what a preset changes before it is applied', () => {
		const before = { name: 'A', watermark: { enabled: false, opacity: 0.8 }, bumpers: { ident_preset_id: null } } as unknown as StudioDraft;
		const p = presetChanges('retro2000', 'ID');
		const diff = diffDraft(before, { ...before, ...p.draft } as StudioDraft);
		expect(diff.map((d) => d.field)).toContain('watermark.enabled');
		expect(diff.find((d) => d.field === 'bumpers.ident_preset_id')).toEqual({ field: 'bumpers.ident_preset_id', from: '', to: 'ID' });
		expect(p.ads).toBe('normal');
	});

	it('lays entries out on the axis', () => {
		const from = Date.parse('2026-12-01T10:00:00Z');
		const to = from + 3_600_000;
		const laid = axis(
			[
				{ starts_at: '2026-12-01T09:30:00Z', ends_at: '2026-12-01T10:30:00Z' },
				{ starts_at: '2026-12-01T10:30:00Z', ends_at: '2026-12-01T10:45:00Z' },
				{ starts_at: '2026-12-01T12:00:00Z', ends_at: '2026-12-01T13:00:00Z' }
			],
			from,
			to
		);
		expect(laid.map((l) => [l.left, l.width])).toEqual([
			[0, 50],
			[50, 25]
		]);
	});
});
