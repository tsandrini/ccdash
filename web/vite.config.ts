import tailwindcss from '@tailwindcss/vite';
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

/** The hub `npm run dev` proxies to: a dev hub on this machine, or the
 * real one by its public URL (`CCDASH_HUB=https://ccdash.example.org`). */
const hub = process.env.CCDASH_HUB ?? 'http://127.0.0.1:7837';

// NOTE: a hub behind a reverse proxy is picked by the request's Host
const toHub = { target: hub, changeOrigin: true };

export default defineConfig({
	plugins: [
		tailwindcss(),
		sveltekit({
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			// NOTE: a single-page app: the hub serves index.html for every route
			adapter: adapter({ fallback: 'index.html', strict: false }),
			// NOTE: the app registers the worker itself, on the built origin only
			serviceWorker: { register: false }
		})
	],
	server: {
		// The API with the live stream, notification buttons, and the view
		// links of reports and attachments (`/reports/<ws>/…` is a page)
		proxy: {
			'/api': toHub,
			'/act': toHub,
			'/reports/-/': toHub,
			'/attachments/-/': toHub
		}
	}
});
