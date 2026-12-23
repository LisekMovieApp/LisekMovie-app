// Faza 50 — the plugin dialog's connection test: a typed key is saved
// first, the outcome is told in words, a skeleton has nothing to test.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/svelte';
import ProviderConfigModal from './ProviderConfigModal.svelte';
import type { ProviderConfig } from '$lib/admin/providers';

const { setProviderApiKey, testProvider } = vi.hoisted(() => ({
	setProviderApiKey: vi.fn(),
	testProvider: vi.fn()
}));

vi.mock('$lib/auth', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/auth')>();
	return { ...actual, getSessionCookieClientSide: () => 'tok' };
});
vi.mock('$lib/admin/providers', async (importOriginal) => {
	const actual = await importOriginal<typeof import('$lib/admin/providers')>();
	return { ...actual, setProviderApiKey, testProvider };
});

const tmdb: ProviderConfig = {
	provider_key: 'tmdb',
	display_name: 'TMDB',
	enabled: true,
	priority: 1,
	is_configured: true,
	key_stored: true,
	key_requirement: 'required',
	covers: ['movies'],
	stage: 'full'
};
const wait = () => new Promise((resolve) => setTimeout(resolve, 0));
const show = (provider: ProviderConfig, onSaved = vi.fn()) =>
	render(ProviderConfigModal, { provider, onClose: vi.fn(), onSaved });

beforeEach(() => {
	setProviderApiKey.mockReset().mockResolvedValue(undefined);
	testProvider.mockReset().mockResolvedValue({ ok: true, code: 'ok' });
});

describe('ProviderConfigModal', () => {
	it('tests the stored key without saving anything', async () => {
		show(tmdb);
		await fireEvent.click(screen.getByRole('button', { name: 'Test connection' }));
		await wait();
		expect(setProviderApiKey).not.toHaveBeenCalled();
		expect(testProvider).toHaveBeenCalledWith('tok', 'tmdb');
		expect(screen.getByRole('status').textContent).toContain('the key is valid');
	});

	it('saves a typed key first and tells a refused one', async () => {
		testProvider.mockResolvedValue({ ok: false, code: 'unauthorized' });
		const onSaved = vi.fn();
		show({ ...tmdb, is_configured: false, key_stored: false }, onSaved);
		const button = screen.getByRole('button', { name: 'Test connection' }) as HTMLButtonElement;
		expect(button.disabled).toBe(true);
		await fireEvent.input(screen.getByLabelText('API key'), { target: { value: ' abc ' } });
		await fireEvent.click(screen.getByRole('button', { name: 'Save and test' }));
		await wait();
		expect(setProviderApiKey).toHaveBeenCalledWith('tok', 'tmdb', 'abc');
		expect(onSaved).toHaveBeenCalled();
		expect(screen.getByRole('status').textContent).toContain('refused the key');
	});

	it('offers no test for a skeleton', () => {
		show({ ...tmdb, stage: 'skeleton' });
		expect(screen.queryByRole('button', { name: 'Test connection' })).toBeNull();
	});
});
