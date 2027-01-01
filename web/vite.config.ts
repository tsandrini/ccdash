import tailwindcss from '@tailwindcss/vite';
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { readFileSync } from 'node:fs';
import { basename } from 'node:path';
import type { IncomingMessage } from 'node:http';
import { connect } from 'node:net';
import { defineConfig, type Connect, type Plugin, type ProxyOptions } from 'vite';
import {
	DEV_KEY_HEADER,
	KEEPS_ITS_KEY,
	KEY_NOT_KNOWN,
	revokedId,
	verdict
} from './src/lib/dev-key.ts';

/** The slot of this checkout's rig and dev servers (`just rig`, `just
 * live`: `target/rig/slot`); 0 for a checkout that never had one. */
function rigSlot(): number {
	try {
		const dir = process.env.CCDASH_RIG_DIR || new URL('../target/rig', import.meta.url).pathname;
		const slot = Number(readFileSync(`${dir}/slot`, 'utf8').trim());
		return Number.isInteger(slot) && slot >= 0 ? slot : 0;
	} catch {
		return 0;
	}
}

/** Which dev server of the checkout's live stack this is (`just live`,
 * `scripts/live.sh`): `demo` on its rig, `real` on a hub in use. None for
 * a plain `npm run dev`. */
const live = (['demo', 'real'] as const).find((name) => name === process.env.CCDASH_LIVE);

/** What it is called: `copy` is the `demo` of a second rig, on a copy of a
 * hub's database. */
const liveAs = live && (process.env.CCDASH_LIVE_AS || live);

/** What a tab of that dev server starts its title with
 * (`src/lib/tab-title.ts`): a mark, the checkout's directory, the data.
 * Empty for every other server and for the build. */
const LIVE_MARK = liveAs ? `◆ ${basename(new URL('..', import.meta.url).pathname)} ${liveAs}` : '';

/** The ports of this checkout's dev servers and of `vite preview`: ccdash's
 * own instead of Vite's 5173 and 4173, which other projects take, and one
 * per checkout by its slot; `real` has a range of its own, so both run at
 * once. NOTE: the one place they are decided; `scripts/slot.sh` repeats
 * the two ranges only to tell a slot that is taken. */
const DEV_PORT = (live === 'real' ? 5230 : 5180) + rigSlot();
const PREVIEW_PORT = 4180 + rigSlot();

/** Whether something on this machine answers on `port` at `host`. */
const answers = (host: string, port: number) =>
	new Promise<boolean>((resolve) => {
		const socket = connect({ host, port });
		const done = (open: boolean) => {
			socket.destroy();
			resolve(open);
		};
		socket.setTimeout(1000, () => done(false));
		socket.once('connect', () => done(true));
		socket.once('error', () => done(false));
	});

/** The ports this process listens on, kept beyond one reading of this
 * file: when it changes, Vite builds the new server beside the running
 * one, which is no other program on its port. */
const OWN_PORTS = Symbol.for('ccdash.own-ports');
const ownPorts = ((globalThis as { [OWN_PORTS]?: Set<number> })[OWN_PORTS] ??= new Set<number>());

/** Refuses to start on a port something else has. NOTE: `strictPort`
 * sees only the address Vite binds itself: beside a server on the other
 * address family `localhost` would be two servers. */
const ownPort = (): Plugin => {
	type Listens = { once(event: 'listening', then: () => void): unknown } | null;
	const refuseTaken = async (port: number, http: Listens) => {
		if (ownPorts.has(port)) return;
		for (const host of ['127.0.0.1', '::1'])
			if (await answers(host, port))
				throw new Error(
					`ccdash: port ${port} is taken (something answers on ${host}): stop it, or pass another port after \`--\` (--port)`
				);
		http?.once('listening', () => ownPorts.add(port));
	};
	return {
		name: 'ccdash-own-port',
		configureServer: (server) =>
			refuseTaken(server.config.server.port ?? DEV_PORT, server.httpServer),
		configurePreviewServer: (server) =>
			refuseTaken(server.config.preview.port ?? PREVIEW_PORT, server.httpServer)
	};
};

/** The hub `npm run dev` proxies to: a dev hub on this machine, or the
 * real one by its public URL (`CCDASH_HUB=https://ccdash.example.org`);
 * `just live` names this checkout's rig for `demo`. */
const hub = process.env.CCDASH_HUB || 'http://127.0.0.1:7837';

/** A key of that hub (`just live`): this machine's requests to the
 * API are signed with it, so the panel is signed in with nothing in the
 * browser. NOTE: it stays in this process: never logged, never in an
 * address, never sent to a client. */
const key = process.env.CCDASH_KEY?.trim() || '';

// NOTE: a hub behind a reverse proxy is picked by the request's Host
const toHub = { target: hub, changeOrigin: true };

/** The requests the proxy signed, to mark the hub's answers to them. */
const signed = new WeakSet<IncomingMessage>();

/** What the hub answers when asked what the key is (`GET /api/v1/me`). */
type KeyIs = { kind: string; id: number | null; label?: string | null; preset?: string | null };

/** What asking the hub came to: what the key is, that the hub refused the
 * key, or an answer that is none (its status; 0 for what is no hub's). */
type HubSaid = { me: KeyIs } | { refused: true } | { status: number };

/** The id of the key's token on the hub, which a Revoke through this
 * server must not name: null for a token without a row (the hub's
 * configured one) and for a key the hub refuses, undefined until the hub
 * has said. */
let ownId: number | null | undefined;
let asking: Promise<HubSaid> | null = null;

/** Asks the hub what the key is, once at a time, and keeps its id
 * (`ownId`). Rejects when no hub answers. NOTE: never the key itself: it
 * goes to the hub alone. */
function askHub(): Promise<HubSaid> {
	asking ??= fetch(new URL('/api/v1/me', hub), { headers: { authorization: `Bearer ${key}` } })
		.then(async (res): Promise<HubSaid> => {
			if (res.status === 401) {
				ownId = null;
				return { refused: true };
			}
			if (!res.ok) return { status: res.status };
			// NOTE: a hub from before keys answers a route it does not know with the panel's page
			if (!res.headers.get('content-type')?.includes('json')) return { status: 0 };
			const me = (await res.json()) as KeyIs;
			ownId = typeof me.id === 'number' ? me.id : null;
			return { me };
		})
		.finally(() => (asking = null));
	return asking;
}

/** What becomes of a request to the API (`verdict`). */
const verdictOn = (req: IncomingMessage) =>
	verdict(
		{
			remoteAddress: req.socket.remoteAddress,
			headers: req.headers,
			method: req.method,
			url: req.url
		},
		ownId
	);

/** A Revoke the key would sign while the hub has not said which token
 * the key is: it may name the key's own row. */
const revokesUnknown = (req: IncomingMessage) =>
	ownId === undefined && revokedId(req) !== null && verdictOn(req) === 'sign';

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
					// NOTE: only `sign`: what would end the key (`keepsItsKey`) never gets it
					if (verdictOn(req) !== 'sign' || revokesUnknown(req)) return;
					proxyReq.setHeader('authorization', `Bearer ${key}`);
					signed.add(req);
				});
				proxy.on('proxyRes', (proxyRes, req) => {
					if (signed.has(req)) proxyRes.headers[DEV_KEY_HEADER] = 'sent';
				});
			}
		}
	: toHub;

/** Answers itself (409) the requests that would end the dev server's own
 * key, `DELETE /api/v1/me` and `DELETE /api/v1/tokens/{its id}` from this
 * machine, and never passes them on: the key is the owner's to end, in
 * the hub's own panel. The same request with a token of its own, from
 * another address, goes on to the hub. A Revoke waits for the hub's word
 * on which token the key is, and is answered here too (502) while there
 * is none. NOTE: `configureServer` puts this before Vite's proxy. */
const keepsItsKey = (): Plugin => {
	const refuse: Connect.NextHandleFunction = (req, res, next) => {
		if (!key) return next();
		const answer = (status: number, error: string) => {
			res.writeHead(status, { 'content-type': 'application/json' });
			res.end(JSON.stringify({ error }));
		};
		const decide = () => {
			if (revokesUnknown(req)) return answer(502, KEY_NOT_KNOWN);
			if (verdictOn(req) !== 'refuse') return next();
			answer(409, KEEPS_ITS_KEY);
		};
		if (!revokesUnknown(req)) return decide();
		void askHub().then(decide, decide);
	};
	return {
		name: 'ccdash-keeps-its-key',
		configureServer: (server) => void server.middlewares.use(refuse),
		// NOTE: `vite preview` proxies as the dev server does
		configurePreviewServer: (server) => void server.middlewares.use(refuse)
	};
};

/** Says at the start whom the key signs in as, or that the hub does not
 * take it, is from before there were keys, or does not answer: asked of
 * the hub (`askHub`), never the key itself. */
const announceKey = (): Plugin => ({
	name: 'ccdash-dev-key',
	apply: 'serve',
	configureServer(server) {
		if (!key) return;
		const log = server.config.logger;
		askHub().then(
			(asked) => {
				if ('refused' in asked)
					return log.warn(
						`ccdash: ${hub} refused the key (CCDASH_KEY): revoked, expired, or another hub's`
					);
				if ('status' in asked)
					return log.warn(
						asked.status
							? `ccdash: ${hub} answered ${asked.status} when asked what the key is`
							: `ccdash: ${hub} answers, but does not know keys: a hub older than this panel, or not a hub`
					);
				const { me } = asked;
				const grant = me.preset ?? 'a set of its own';
				// NOTE: a rig's own token is the hub's configured one, which has no label
				const who =
					me.kind === 'bootstrap' ? "the hub's configured token" : `the ${me.kind} "${me.label}"`;
				log.info(
					`ccdash: ${hub} as ${who} (${grant}); only this machine's requests are signed with it`
				);
			},
			(e: Error & { cause?: { code?: string } }) =>
				log.warn(
					e instanceof SyntaxError
						? `ccdash: ${hub} answered what a hub does not (${e.message})`
						: `ccdash: no hub answers at ${hub} (${e.cause?.code ?? e.message})`
				)
		);
	}
});

export default defineConfig({
	plugins: [
		ownPort(),
		keepsItsKey(),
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
	define: { __CCDASH_LIVE__: JSON.stringify(LIVE_MARK) },
	// NOTE: two dev servers of one web/ would rewrite each other's optimized dependencies; .svelte-kit they share, written only where it differs and the same from both
	...(live ? { cacheDir: `node_modules/.vite-${liveAs}` } : {}),
	preview: { port: PREVIEW_PORT, strictPort: true },
	server: {
		port: DEV_PORT,
		strictPort: true,
		// NOTE: `just rig up` builds the panel beside a running dev server, whose pages would reload with build/index.html
		watch: { ignored: [`${new URL('./build', import.meta.url).pathname}/**`] },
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
