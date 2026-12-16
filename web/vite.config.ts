import tailwindcss from '@tailwindcss/vite';
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import type { IncomingMessage } from 'node:http';
import { defineConfig, type Plugin, type ProxyOptions } from 'vite';
import { DEV_KEY_HEADER, signs } from './src/lib/dev-key.ts';

/** The hub `npm run dev` proxies to: a dev hub on this machine, or the
 * real one by its public URL (`CCDASH_HUB=https://ccdash.example.org`). */
const hub = process.env.CCDASH_HUB || 'http://127.0.0.1:7837';

/** A key of that hub (`just panel-live`): this machine's requests to the
 * API are signed with it, so the panel is signed in with nothing in the
 * browser. NOTE: it stays in this process: never logged, never in an
 * address, never sent to a client. */
const key = process.env.CCDASH_KEY?.trim() || '';

// NOTE: a hub behind a reverse proxy is picked by the request's Host
const toHub = { target: hub, changeOrigin: true };

/** The requests the proxy signed, to mark the hub's answers to them. */
const signed = new WeakSet<IncomingMessage>();

/** The API's proxy. With a key, a request this machine made (`signs`)
 * gets it as its bearer, in the place of whatever the browser sent, and
 * the answer says so (the panel then knows whose refusal a 401 is). A
 * request from any other address goes on as it came, with the token of
 * its own browser. */
const api: ProxyOptions = key
	? {
			...toHub,
			configure(proxy) {
				proxy.on('proxyReq', (proxyReq, req) => {
					if (!signs({ remoteAddress: req.socket.remoteAddress, headers: req.headers })) return;
					proxyReq.setHeader('authorization', `Bearer ${key}`);
					signed.add(req);
				});
				proxy.on('proxyRes', (proxyRes, req) => {
					if (signed.has(req)) proxyRes.headers[DEV_KEY_HEADER] = 'sent';
				});
			}
		}
	: toHub;

/** Says at the start whom the key signs in as, or that the hub does not
 * take it, is from before there were keys, or does not answer: asked of
 * the hub once, never the key itself. */
const announceKey = (): Plugin => ({
	name: 'ccdash-dev-key',
	apply: 'serve',
	configureServer(server) {
		if (!key) return;
		const log = server.config.logger;
		const noAnswer = (e: Error & { cause?: { code?: string } }) =>
			log.warn(`ccdash: no hub answers at ${hub} (${e.cause?.code ?? e.message})`);
		fetch(new URL('/api/v1/me', hub), { headers: { authorization: `Bearer ${key}` } })
			.then(async (res) => {
				if (res.status === 401)
					return log.warn(
						`ccdash: ${hub} refused the key (CCDASH_KEY): revoked, expired, or another hub's`
					);
				if (!res.ok)
					return log.warn(`ccdash: ${hub} answered ${res.status} when asked what the key is`);
				// NOTE: a hub from before keys answers a route it does not know with the panel's page
				if (!res.headers.get('content-type')?.includes('json'))
					return log.warn(
						`ccdash: ${hub} answers, but does not know keys: a hub older than this panel, or not a hub`
					);
				const me = (await res.json()) as { kind: string; label?: string; preset?: string };
				const grant = me.preset ?? 'a set of its own';
				log.info(
					`ccdash: ${hub} as the ${me.kind} "${me.label ?? ''}" (${grant}); only this machine's requests are signed with it`
				);
			}, noAnswer)
			.catch((e: Error) => log.warn(`ccdash: ${hub} answered what a hub does not (${e.message})`));
	}
});

export default defineConfig({
	plugins: [
		announceKey(),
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
	// NOTE: xterm.js breaks when its modules are minified again for an older target
	build: { target: 'es2022' },
	server: {
		// The API with the live stream, notification buttons, the view links
		// of reports and attachments (`/reports/<ws>/…` is a page), and the
		// shells' sockets
		proxy: {
			'/api': api,
			'/act': toHub,
			'/reports/-/': toHub,
			'/attachments/-/': toHub,
			'/terminals/-/': { ...toHub, ws: true }
		}
	}
});
