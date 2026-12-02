// Faza 32 — a 404 picture is asked for once per tab.
import { describe, it, expect } from 'vitest';
import { isMissing, markMissing } from './missingImages';

describe('missing pictures', () => {
	it('remembers a 404 regardless of the token in the address', () => {
		expect(isMissing('/api/media/x/backdrop')).toBe(false);
		markMissing('/api/media/x/backdrop?token=a');
		expect(isMissing('/api/media/x/backdrop?token=b')).toBe(true);
		expect(isMissing('/api/media/y/backdrop')).toBe(false);
	});
});
