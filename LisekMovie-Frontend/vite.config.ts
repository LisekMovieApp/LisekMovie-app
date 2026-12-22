import { defineConfig } from 'vitest/config';
import tailwindcss from '@tailwindcss/vite';
import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';

// Faza 47: the version of this build. Open tabs compare it with
// `/_app/version.json` (every 90 s, and when the server comes back after a
// restart) and offer "Odśwież" when the server runs a newer one. The
// commit (Faza 45, exported by update-linux.sh) plus the build time: two
// builds of the same commit with local changes still differ.
const commit = (process.env.LISEK_GIT_COMMIT ?? process.env.LISEK_BUILD_COMMIT ?? '').trim().slice(0, 12);
// The config is read more than once per build (client and server): the
// name is made once and kept in the environment, or the server's HTML and
// the client's files would disagree on it.
const versionName = (process.env.LISEK_WEB_VERSION ||= `${commit || 'local'}-${Date.now().toString(36)}`);

export default defineConfig({
	plugins: [
		tailwindcss(),
		sveltekit({
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			adapter: adapter(),
			// Faza 49 (SEC-002): what pages may load. SvelteKit adds a nonce
			// for its own start script; `server.js` adds the WebSocket address
			// and can turn this into a report or off (LISEK_CSP).
			csp: {
				mode: 'nonce',
				directives: {
					'default-src': ['self'],
					'script-src': ['self'],
					// Inline styles: progress bars, posters' colours, epub.js.
					'style-src': ['self', 'unsafe-inline', 'blob:'],
					// https: the pictures of search results in "Popraw dopasowanie"
					// and the editors come straight from TMDB, TVDB and others.
					'img-src': ['self', 'data:', 'blob:', 'https:'],
					'font-src': ['self', 'data:', 'blob:'],
					'media-src': ['self', 'blob:'],
					'connect-src': ['self', 'blob:'],
					'worker-src': ['self', 'blob:'],
					'frame-src': ['self', 'blob:'],
					'manifest-src': ['self'],
					'object-src': ['none'],
					'base-uri': ['self'],
					'form-action': ['self'],
					'frame-ancestors': ['self']
				}
			},
			version: { name: versionName, pollInterval: 90_000 }
		})
	],
	server: {
		// Forward /api/* to the Rust backend during `npm run dev`, both for
		// browser fetches and for SvelteKit's server-side `load` fetches
		// (those resolve relative URLs against this same dev server, so the
		// proxy applies to them too). Production deployment reverse-proxies
		// the two behind one origin instead — see the deployment notes
		// planned for the packaging phase.
		proxy: {
			'/api': { target: 'http://localhost:8080', ws: true },
			'/iptv': { target: 'http://localhost:8080' }
		}
	},
	test: {
		expect: { requireAssertions: true },
		projects: [
			{
				extends: './vite.config.ts',
				test: {
					name: 'server',
					environment: 'node',
					include: ['src/**/*.{test,spec}.{js,ts}'],
					exclude: ['src/**/*.svelte.{test,spec}.{js,ts}']
				}
			},
			// Runda 10: the first Svelte-component-level tests in this
			// project (`*.svelte.test.ts`) — proving the `/library/[id]`
			// and `/media/[id]` navigation fix actually re-fetches and
			// clears stale content on an id change requires mounting the
			// real component and simulating a route param change, which
			// the "server"/node project above can't do at all (it has no
			// DOM). See `vitest-setup-client.ts` and
			// `src/lib/testing/mockPageState.svelte.ts`.
			{
				extends: './vite.config.ts',
				// Without this, Vite resolves `svelte`'s package.json `exports`
				// using its default (node/SSR) conditions even under the jsdom
				// environment below — `mount()` (client-side) doesn't exist on
				// that build, only the server-side `render()` does, so every
				// `@testing-library/svelte` `render()` call fails with
				// "`mount(...)` is not available on the server". The `browser`
				// condition is what makes it resolve Svelte's actual client
				// runtime instead.
				resolve: {
					conditions: ['browser']
				},
				test: {
					name: 'client',
					environment: 'jsdom',
					include: ['src/**/*.svelte.{test,spec}.{js,ts}'],
					setupFiles: ['./vitest-setup-client.ts']
				}
			}
		]
	}
});
