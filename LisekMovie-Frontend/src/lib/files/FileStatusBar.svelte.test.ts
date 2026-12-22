import { render } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import Host from './FileStatusHost.test.svelte';

// Faza 49 (BUG-002): leaving the page while the file status was on its way
// threw "Cannot read properties of null (reading 'id')" twice, once in
// `.then` and again in `.catch`, where nothing caught it.
const failures: unknown[] = [];
const onFailure = (reason: unknown) => failures.push(reason);

afterEach(() => {
	process.off('unhandledRejection', onFailure);
	vi.unstubAllGlobals();
});

it.each([true, false])('leaving before the answer (ok: %s) breaks nothing', async (ok) => {
	process.on('unhandledRejection', onFailure);
	let answer: (r: Response) => void = () => {};
	vi.stubGlobal(
		'fetch',
		vi.fn(() => new Promise<Response>((resolve) => (answer = resolve)))
	);
	const view = render(Host, { item: { id: 'a' } });
	await vi.waitFor(() => expect(fetch).toHaveBeenCalled());
	await view.rerender({ item: null });
	answer(new Response(JSON.stringify({ state: 'missing' }), { status: ok ? 200 : 500 }));
	await new Promise((r) => setTimeout(r, 20));
	expect(failures).toEqual([]);
	expect(view.container.textContent?.trim()).toBe('');
});
