// The viewport sweep: opens the panel's main pages on a running demo hub
// (`ccdash demo`) at the sizes ccdash is used at, checks each for what
// breaks first on a small screen, and writes a screenshot of every page.
//
//   node web/scripts/viewports.mjs [--base http://127.0.0.1:7840] [--out DIR] [--only phone-small,laptop]
//                                  [--route /projects]… [--full] [--as read-only|sessions:read,…[@acme,…]]
//   node web/scripts/viewports.mjs --rig DIR [the same, without --base] [--do STEP]… [--scene NAME]…
//   node web/scripts/viewports.mjs --scenes
//
// With `--route` (repeatable) it opens those pages instead of the main
// ones: any hub will do then (`just rig shot`), not only the demo. With
// `--full` a screenshot is of the whole page, however far it scrolls (a
// settings page is longer than a screen); the checks are still made at
// the viewport's own size. With `--as` the panel is signed in with a key
// of that preset (`owner`, `read-only`, `observer`) or of those
// permissions (codes with commas between), made for the sweep with
// `--token` and revoked after it: the pages as such a key sees them. After
// an `@` come the workspaces the key is held to (`owner@acme`). A request
// the hub refuses for a missing permission and an error on the console are
// problems then (the panel must not ask for what its token may not do),
// so is a control switched off for an owner, and a key that may not reply
// types into a session's composer, which must send nothing. For a key
// held to some workspaces every request of the API the hub does not take
// is a problem (a 404 too: the panel must not ask for what its token does
// not see), unless the hub's own token gets the same answer; a main page
// of a session the key does not see is left out, with a line. Each page's
// line says how many controls are off for the key, and for which codes.
//
// With `--do` (repeatable) the routes get steps before their picture: a
// click, a field filled, a key pressed, a check that something is there,
// a picture in between (`scenes.ts` reads them). `--scene` runs the kept
// ones of `web/scenes/`, `--scenes` lists them. Steps click, so they run
// on this checkout's rig and nowhere else: `--rig` is the rig's
// directory, its address is asked of `scripts/rig.sh where`, and no
// `--base` is taken with it. Each sequence has a browser context, a key
// (with `as`) and rows of its own, and what it made on the rig (tokens)
// is revoked after it. A step that cannot be done ends its sequence with
// a picture of the page as it was. What is open over the page (a dialog,
// a menu) is checked at every picture like the page itself: no wider
// than the screen, nothing in it scrolling sideways or cut off. A line
// that quotes the page leaves out a key's secret and a link's token.
// Steps press keys and type as the default settings take them: a rig
// whose Vim keys are on at a viewport they run at (`just rig prefs`,
// Settings › Composer; `auto` is on where there is a mouse) is refused
// for them. Whatever else was set on a rig since its start gets a line
// at every sweep, since the pictures are taken with it.
//
// Needs `PLAYWRIGHT_CORE` (the playwright-core package directory) and
// `PLAYWRIGHT_BROWSERS_PATH`; docs/development.md has the Nix lines.
// Exits 1 when a check fails, 2 when it could not start.

import { spawnSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { asSet, named, setHere, since, vimAt, vimKeys } from './prefs.ts';
import {
	grantOf,
	grantWord,
	isHeld,
	parseDo,
	parseScenes,
	pickScenes,
	Refused,
	shotFile,
	slug,
	unsecret,
	VIEWPORTS,
	wordsOf
} from './scenes.ts';

/** The demo's sessions on the owner's turn and at work, which adds Stop (`crates/hub/src/demo/script.rs`). */
const SESSION = '9c6e2a0b-4d8f-4b1c-d5e9-7a3f0c6b4e8a';
const WORKING = '7a4c0e8f-2b6d-4f9a-b3c7-5e1d8a4f2c6e';
const PAGES = [
	['now', '/'],
	['sessions', '/sessions'],
	['chat', `/sessions/${SESSION}`],
	['chat-working', `/sessions/${WORKING}`],
	['projects', '/projects'],
	['machines', '/machines'],
	['files', '/files'],
	['settings', '/settings/appearance']
];
/** The chat must keep at least this share of a session page's height. */
const MIN_CHAT_SHARE = 0.4;
const MIN_CHAT_SHARE_LANDSCAPE = 0.15;
/** The composer's buttons are one row: its bar is at most this tall, in root em. */
const MAX_BAR_REM = 3;
/** The tallest whole page `--full` takes, in CSS pixels. */
const MAX_FULL_HEIGHT = 20000;
/** Longer than the composer waits before it saves a draft (`DRAFT_DEBOUNCE_MS`). */
const DRAFT_WAIT_MS = 1500;
/** How long a step waits for what it acts on, `wait` for what takes long to come. */
const STEP_MS = 4000;
const WAIT_MS = 15000;
/** The longest a picture waits for what a step set off to stop moving (a dialog fades in). */
const SETTLE_MS = 1500;
/** How many permissions a line names of the controls that are off, before "N more". */
const MAX_CODES = 6;
/** What opens over the page; each is checked like the page itself. */
const OVERLAYS = ['dialog', 'alertdialog', 'menu', 'listbox', 'tooltip'];
const SCENES = join(import.meta.dirname, '../scenes');

const { values: args } = parseArgs({
	options: {
		base: { type: 'string' },
		out: { type: 'string', default: 'viewports' },
		only: { type: 'string' },
		route: { type: 'string', multiple: true },
		full: { type: 'boolean', default: false },
		as: { type: 'string' },
		token: { type: 'string' },
		rig: { type: 'string' },
		do: { type: 'string', multiple: true },
		scene: { type: 'string', multiple: true },
		scenes: { type: 'boolean', default: false }
	}
});

/** A session's page, with the chat and the composer. */
const isChat = (path) => /^\/sessions\/[0-9a-f-]{36}/.test(path);

/** The scene files of `web/scenes`, by their name. */
function sceneFiles() {
	const files = new Map();
	for (const file of readdirSync(SCENES).sort())
		if (file.endsWith('.scenes'))
			files.set(
				file.replace(/\.scenes$/, ''),
				parseScenes(readFileSync(join(SCENES, file), 'utf8'), `web/scenes/${file}`)
			);
	return files;
}

function listScenes() {
	console.log('Scenes (just rig shot --scene <file>, or <file>/<scene> for one):');
	for (const [name, file] of sceneFiles()) {
		console.log(`  ${name}: ${file.about} (${file.viewports?.join(', ') ?? 'every viewport'})`);
		for (const scene of file.scenes) {
			// NOTE: a scene that does not end in a `shot` gets one of its end
			const shots =
				scene.steps.filter((step) => step.kind === 'shot').length +
				(scene.steps.at(-1)?.kind === 'shot' ? 0 : 1);
			console.log(
				`    ${scene.name.padEnd(18)} ${scene.route}, ${shots} ${shots > 1 ? 'pictures' : 'picture'}, as ${scene.as ?? "the rig's token"}`
			);
		}
	}
}

/** The viewports `--only` names, in its order; without it every job's own. */
const only = args.only?.split(',');

/**
 * What the sweep opens: a page or a scene, at some viewports, with the
 * rows and steps it has. A scene, and a page with steps, is `own`: it
 * gets a context, a key and rows to itself.
 */
function jobs() {
	const notRoutes = (args.route ?? []).filter((route) => !route.startsWith('/'));
	if (notRoutes.length) throw new Refused(`A route starts with "/": ${notRoutes.join(', ')}.`);
	const unknown = (only ?? []).filter((name) => !VIEWPORTS[name]);
	if (unknown.length)
		throw new Refused(
			`Unknown viewport ${unknown.join(', ')}; there are ${Object.keys(VIEWPORTS).join(', ')}.`
		);
	if (args.do && !args.route) throw new Refused('--do goes with the route it is done on.');
	const done = parseDo(args.do ?? []);
	const routes = args.route?.map((route) => [slug(route), route]);
	const pages = (routes ?? (args.scene ? [] : PAGES)).map(([label, path]) => ({
		name: path,
		label,
		path,
		as: args.as,
		viewports: only ?? Object.keys(VIEWPORTS),
		...done,
		own: done.rows.length > 0 || done.steps.length > 0
	}));
	const files = args.scene ? sceneFiles() : new Map();
	const scenes = (args.scene ?? [])
		.flatMap((wanted) => pickScenes(files, wanted))
		.map((scene) => ({
			name: `${scene.file}/${scene.name}`,
			label: `${scene.file}-${scene.name}`,
			path: scene.route,
			as: args.as ?? scene.as,
			viewports: only ?? scene.viewports ?? Object.keys(VIEWPORTS),
			rows: scene.rows,
			steps: scene.steps,
			own: true
		}));
	// NOTE: only `--as` is in a file's name: a scene's own key is part of what the scene is
	return [...pages, ...scenes].map((job) => ({
		...job,
		suffix: args.as ? `-as-${slug(args.as)}` : ''
	}));
}

/**
 * Where the sweep goes: with `--rig` this checkout's running rig, as
 * `rig.sh where` names it (it refuses a rig that is down); else `--base`.
 */
function where(own) {
	if (args.rig === undefined) {
		if (own)
			throw new Refused(
				'Steps and scenes click, so they run on the rig of this checkout and nowhere else: `just rig up`, then `just rig shot …`.'
			);
		return { base: args.base ?? 'http://127.0.0.1:7840', token: args.token ?? 'demo' };
	}
	if (args.base !== undefined || args.token !== undefined)
		throw new Refused('--rig finds the address and the token itself: no --base, no --token.');
	const asked = spawnSync(join(import.meta.dirname, '../../scripts/rig.sh'), ['where'], {
		env: { ...process.env, CCDASH_RIG_DIR: resolve(args.rig) },
		encoding: 'utf8'
	});
	if (asked.status !== 0)
		throw new Refused((asked.stderr || String(asked.error ?? 'rig.sh where failed')).trim());
	const [base, token] = asked.stdout.trim().split('\n');
	return { base, token };
}

/** What is wrong with the page as it stands; empty when nothing is. */
async function problems(page, chat, landscape) {
	const found = await page.evaluate((overlays) => {
		const out = [];
		const root = document.documentElement;
		if (root.scrollWidth > innerWidth)
			out.push(`the page is ${root.scrollWidth - innerWidth}px wider than the screen`);
		// NOTE: the page scrolls inside `main`: what is too wide there scrolls it sideways, not the root
		const main = document.querySelector('main');
		if (main && main.scrollWidth > main.clientWidth + 1)
			out.push(
				`the page's content is ${main.scrollWidth - main.clientWidth}px wider than the screen: it scrolls sideways`
			);
		const open = overlays.map((role) => `[role=${role}]`);
		/** What a control is called: a field has no text of its own. */
		const label = (el) =>
			el.getAttribute('aria-label') ||
			el.textContent.trim() ||
			el.getAttribute('placeholder') ||
			`<${el.tagName.toLowerCase()}>`;
		const controls = [
			'main button, main a, header button, footer button',
			...open.map((over) => `${over} button, ${over} a, ${over} input`)
		];
		for (const el of document.querySelectorAll(controls.join(', '))) {
			const box = el.getBoundingClientRect();
			if (!box.width || !box.height) continue;
			// NOTE: inside a scrolling strip (quick replies, a table) is not off the screen
			let strip = false;
			// NOTE: `main` scrolls the page down, which makes it scroll sideways too: it is no strip
			for (let up = el.parentElement; up && !strip && up !== main; up = up.parentElement)
				strip = /auto|scroll/.test(getComputedStyle(up).overflowX);
			if (!strip && box.right > innerWidth + 1)
				out.push(`"${label(el).slice(0, 30)}" runs off the right edge`);
		}
		const px = (n) => `${Math.round(n)}px`;
		const named = (el) => {
			const heading = el.querySelector('h1, h2, h3, [data-slot$=title]')?.textContent;
			const name = (el.getAttribute('aria-label') ?? heading ?? el.textContent ?? '').trim();
			return `the ${el.getAttribute('role')} "${name.replace(/\s+/g, ' ').slice(0, 30)}"`;
		};
		const part = (el) => {
			const id = el.closest('[data-testid]')?.getAttribute('data-testid');
			return `<${el.tagName.toLowerCase()}>${id ? ` of ${id}` : ''} "${el.textContent.trim().replace(/\s+/g, ' ').slice(0, 30)}"`;
		};
		for (const over of document.querySelectorAll(open.join(', '))) {
			const box = over.getBoundingClientRect();
			if (!box.width || !box.height) continue;
			if (box.width > innerWidth + 1)
				out.push(`${named(over)} is ${px(box.width - innerWidth)} wider than the screen`);
			else if (box.left < -1 || box.right > innerWidth + 1)
				out.push(
					`${named(over)} runs ${px(Math.max(-box.left, box.right - innerWidth))} off the ${box.left < -1 ? 'left' : 'right'} edge`
				);
			// NOTE: taller than the screen is fine where it scrolls: a box that itself ends below the screen does not
			if (box.top < -1 || box.bottom > innerHeight + 1)
				out.push(
					`${named(over)} runs ${px(Math.max(-box.top, box.bottom - innerHeight))} off the screen's ${box.top < -1 ? 'top' : 'bottom'}: what is there cannot be reached`
				);
			for (const el of [over, ...over.querySelectorAll('*')]) {
				const more = el.scrollWidth - el.clientWidth;
				// NOTE: a field scrolls its own text; one pixel wide is for screen readers only
				if (more <= 1 || el.clientWidth <= 1 || el.matches('input, textarea, select')) continue;
				// NOTE: what is folded away has a width all the same
				if (!el.checkVisibility()) continue;
				// NOTE: a hand moves what is in it (a picture zoomed into)
				if (el.matches('[data-pans]')) continue;
				// NOTE: a wide table in a text scrolls by itself, as in the chat
				if (el.matches('.prose-chat table')) continue;
				const style = getComputedStyle(el);
				// NOTE: what overflows visibly shows up where it is clipped, or off the edge above
				if (style.overflowX === 'visible' || style.textOverflow === 'ellipsis') continue;
				out.push(
					`${part(el)} in ${named(over)} ${/auto|scroll/.test(style.overflowX) ? 'scrolls sideways' : 'is cut off'} by ${px(more)}`
				);
			}
		}
		return out;
	}, OVERLAYS);
	if (!chat) return found;
	const session = await page.evaluate(() => {
		const footer = document.querySelector('footer');
		const tabs = document.querySelector('[role=tablist]');
		if (!footer || !tabs) return null;
		// NOTE: a subagent has the page: the chat is behind it, as it was left
		if (!tabs.checkVisibility()) return { behind: true };
		const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
		return {
			bar: (footer.querySelector('[data-composer-bar]')?.getBoundingClientRect().height ?? 0) / rem,
			chat: (footer.getBoundingClientRect().top - tabs.getBoundingClientRect().bottom) / innerHeight
		};
	});
	if (!session) return [...found, 'the session page has no composer'];
	if (session.behind) return found;
	if (!session.bar || session.bar > MAX_BAR_REM)
		found.push(`the composer's buttons take ${session.bar.toFixed(1)} rem: more than one row`);
	const least = landscape ? MIN_CHAT_SHARE_LANDSCAPE : MIN_CHAT_SHARE;
	if (session.chat < least)
		found.push(
			`the chat has ${Math.round(session.chat * 100)}% of the height, under ${least * 100}%`
		);
	return found;
}

/**
 * The tables that do not show all their columns. On a PC that is a
 * problem (docs/development.md, "Interface conventions"); on a phone or a
 * tablet a table may scroll sideways in its own place.
 */
const wideTables = (page) =>
	page.evaluate(() => {
		const out = [];
		for (const table of document.querySelectorAll('table')) {
			// NOTE: a table somebody wrote is as wide as they made it
			if (!table.checkVisibility() || table.matches('.prose-chat table')) continue;
			for (let up = table; up && up.tagName !== 'MAIN'; up = up.parentElement) {
				const more = up.scrollWidth - up.clientWidth;
				if (more <= 1 || getComputedStyle(up).overflowX === 'visible') continue;
				const heads = [...table.querySelectorAll('thead th')].map((th) => th.textContent.trim());
				const name = table.getAttribute('aria-label') ?? heads.filter(Boolean).join(', ');
				out.push(
					`the table "${name.slice(0, 60)}" is ${more}px wider than its place (${up.clientWidth}px)`
				);
				break;
			}
		}
		return out;
	});

/** The reason of every control the page shows switched off for its token (`data-denied`). */
const deniedControls = (page) =>
	page.evaluate(() =>
		[...document.querySelectorAll('[data-denied]')]
			.filter((el) => el.getBoundingClientRect().width)
			.map((el) => el.getAttribute('title') ?? '')
	);
/**
 * The codes a page's denied controls name, each with its count:
 * ` (sessions:reply ×3)`. What is off for more than one code (a preset a
 * key cannot hand out) is counted as `several`.
 */
function codes(denied) {
	const count = new Map();
	for (const why of denied) {
		const named = why.match(/missing (.+)$/)?.[1];
		const code = !named ? 'no reason given' : /[ ,]/.test(named) ? 'several' : named;
		count.set(code, (count.get(code) ?? 0) + 1);
	}
	const each = [...count].map(([code, n]) => `${code} ×${n}`);
	// NOTE: a key that holds little has a picker with every other permission off
	if (each.length > MAX_CODES) each.splice(MAX_CODES, Infinity, `${each.length - MAX_CODES} more`);
	return each.length ? ` (${each.join(', ')})` : '';
}

/** Waits for what a step set off to be drawn: two frames, then every animation that ends. */
const settled = (page) =>
	page.evaluate(async (most) => {
		const frame = () => new Promise((done) => requestAnimationFrame(done));
		await frame();
		await frame();
		// NOTE: a spinner never ends
		const ending = document
			.getAnimations()
			.filter((a) => Number.isFinite(a.effect?.getComputedTiming().endTime ?? Infinity));
		await Promise.race([
			Promise.allSettled(ending.map((a) => a.finished)),
			new Promise((done) => setTimeout(done, most))
		]);
	}, SETTLE_MS);

/**
 * How much taller the window has to be for `--full` to show everything:
 * the page scrolls inside `main`, and what is open over it inside itself.
 */
const hidden = (page) =>
	page.evaluate((overlays) => {
		const shown = (el) => el.getBoundingClientRect().height > 0;
		const over = [...document.querySelectorAll(overlays.map((role) => `[role=${role}]`).join(', '))]
			.filter(shown)
			.at(-1);
		if (!over) {
			const main = document.querySelector('main');
			return main ? main.scrollHeight - main.clientHeight : 0;
		}
		const scrolling = [over, ...over.querySelectorAll('*')].filter((el) =>
			/auto|scroll/.test(getComputedStyle(el).overflowY)
		);
		return Math.max(0, ...scrolling.map((el) => el.scrollHeight - el.clientHeight));
	}, OVERLAYS);

let base, token, browser;
/** The keys of the pages without steps, by what they are signed in as: one for the sweep. */
const shared = new Map();
let failed = 0;

/** The hub's API as the rig's own token (or `--token`). */
const api = (path, init = {}) =>
	fetch(`${base}/api/v1/${path}`, {
		...init,
		headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' }
	});
const revoke = (id) => api(`tokens/${id}`, { method: 'DELETE' }).catch(() => {});

/** Makes a token; `what` names it where the hub refuses. */
async function mint(body, what) {
	const made = await api('tokens', { method: 'POST', body: JSON.stringify(body) }).catch((e) => ({
		ok: false,
		status: 0,
		text: async () => String(e)
	}));
	if (!made.ok) throw new Refused(`No ${what} from ${base}: ${made.status} ${await made.text()}`);
	return made.json();
}

/** The key the panel is signed in with (`as`), for a day at most. */
async function mintKey(as) {
	const { token, secret } = await mint(
		{ label: `shots as ${as}`, kind: 'key', expires_in_days: 1, ...grantOf(as) },
		`${as} key`
	);
	const owner = grantWord(as) === 'owner';
	return {
		id: token.id,
		secret,
		owner,
		replies: owner || as.includes('sessions:reply'),
		held: isHeld(as)
	};
}

/**
 * Whether a key held to some workspaces sees the session a page is of:
 * asked of the hub as that key. A page out of its sight is left out of
 * the sweep, since the panel gives such a key no link to it.
 */
async function inSight(key, path) {
	const id = path.match(/^\/sessions\/([0-9a-f-]{36})/)?.[1];
	if (!id || !key?.held) return true;
	key.sees ??= fetch(`${base}/api/v1/snapshot`, {
		headers: { Authorization: `Bearer ${key.secret}` }
	})
		.then((res) => res.json())
		.then((snap) => new Set(snap.sessions.map((session) => session.id)));
	return (await key.sees).has(id);
}

/**
 * Notes an answer of 400 or more that a key held to some workspaces got,
 * unless the rig's own token gets the same for the question (a `GET`
 * asked again as that token): then it is the rig's, not the limit's
 * (the workspace sync is off there).
 */
async function notTaken(s, res) {
	const req = res.request();
	const { pathname, search } = new URL(res.url());
	if (req.method() === 'GET') {
		const own = await api(pathname.replace(/^\/api\/v1\//, '') + search).catch(() => null);
		if (own?.status === res.status()) return;
	}
	s.errors.push(`not taken (${res.status()}): ${req.method()} ${pathname}`);
}

/** Makes a row a scene asked for; the token's id. */
async function mintRow(row, job) {
	const key = row.kind === 'key';
	const life = key && (row.days ?? row.ended) ? { expires_in_days: row.days ?? 1 } : {};
	const { token } = await mint(
		{ label: row.label, kind: key ? 'key' : 'device', ...row.grant, ...life },
		`\`${row.line}\` of ${job.name}`
	);
	if (row.ended) {
		// NOTE: the hub makes no key that has ended: its end is moved back in the rig's own database
		const { DatabaseSync } = await import('node:sqlite');
		const db = new DatabaseSync(join(args.rig, 'hub/ccdash.db'), { timeout: 2000 });
		db.prepare('UPDATE tokens SET expires_at = ? WHERE id = ?').run(
			Date.now() - row.ended * 86_400_000,
			token.id
		);
		db.close();
	}
	return token.id;
}

/**
 * A signed-in page at a viewport. For a job that is `own`: its key and
 * rows are made first, and every token its page makes is noted, to be
 * revoked by {@link close}.
 */
async function open(name, job) {
	const [width, height, deviceScaleFactor, touch] = VIEWPORTS[name];
	const s = {
		name,
		width,
		height,
		landscape: width > height && touch,
		/** A screen on a desk or a lap: wide, with a mouse. */
		pc: width > height && !touch,
		errors: [],
		/** While a key that may not reply types into the composer. */
		typing: false,
		tokens: [],
		reading: [],
		/** The answers a held key got that are being asked of the rig's own token. */
		comparing: []
	};
	try {
		if (job.as && job.own) {
			s.key = await mintKey(job.as);
			s.tokens.push(s.key.id);
		} else if (job.as) {
			if (!shared.has(job.as)) shared.set(job.as, await mintKey(job.as));
			s.key = shared.get(job.as);
		}
		for (const row of job.rows) s.tokens.push(await mintRow(row, job));
		s.context = await browser.newContext({
			viewport: { width, height },
			screen: { width, height },
			deviceScaleFactor,
			isMobile: touch,
			hasTouch: touch
		});
		if (job.own)
			await s.context.route(
				(url) => url.protocol.startsWith('http') && url.origin !== new URL(base).origin,
				(route) => {
					s.errors.push(`asked for ${route.request().url().slice(0, 100)}: not the rig`);
					return route.abort();
				}
			);
		const page = (s.page = await s.context.newPage());
		page.on('pageerror', (e) => s.errors.push(String(e)));
		if (s.key || job.own) {
			page.on('response', (res) => {
				const path = new URL(res.url()).pathname;
				if (res.status() === 403) s.errors.push(`refused (403): ${res.request().method()} ${path}`);
				// NOTE: out of a held key's sight is "not there": the panel must not ask for it either
				else if (s.key?.held && res.status() >= 400 && path.startsWith('/api/'))
					s.comparing.push(notTaken(s, res));
				if (job.own && res.ok() && res.request().method() === 'POST' && path === '/api/v1/tokens')
					s.reading.push(res.json().then((made) => s.tokens.push(made.token.id)));
			});
			page.on('console', (msg) => {
				// NOTE: the browser's own line for a failed request; a refusal is counted above
				if (msg.type() === 'error' && !msg.text().startsWith('Failed to load resource'))
					s.errors.push(`console: ${msg.text().slice(0, 120)}`);
			});
			page.on('request', (req) => {
				if (s.typing && req.method() !== 'GET')
					s.errors.push(`sent while typing: ${req.method()} ${new URL(req.url()).pathname}`);
			});
		}
		try {
			await page.goto(`${base}/#token=${s.key?.secret ?? token}`);
			await page.waitForSelector('main');
		} catch {
			throw new Refused(
				`No panel answers at ${base}: start \`ccdash demo\` or a rig first, or pass --base.`
			);
		}
		return s;
	} catch (e) {
		await close(s);
		throw e;
	}
}

/** Ends a page's context and revokes what was made for it and by it. */
async function close(s) {
	await Promise.allSettled(s.reading);
	await s.context?.close();
	for (const id of s.tokens) await revoke(id);
}

/** Why a step could not be done, in a line. */
async function why(page, step, e) {
	const said = String(e?.message ?? e).split('\n')[0];
	if (!step.target) return said;
	if (step.kind === 'gone') return 'it is still there';
	const all = page.locator(step.target);
	let count;
	try {
		count = await all.count();
	} catch {
		// NOTE: a selector Playwright cannot read
		return said;
	}
	if (!count) return 'nothing matches it';
	const shown = all.filter({ visible: true });
	const seen = await shown.count();
	if (!seen) return `it matches ${count}, none of them shown`;
	const text = async (at) => (await at.innerText()).trim().replace(/\s+/g, ' ').slice(0, 80);
	if (step.kind === 'see') return `it is there, but says "${await text(shown.first())}"`;
	if (step.kind === 'wait') return said;
	if (seen > 1) return `it matches ${seen} that are shown: narrow it (… >> nth=0)`;
	if (await shown.isDisabled()) {
		const reason = await shown.getAttribute('title');
		return `it is switched off${reason ? `: ${reason}` : ''}`;
	}
	if (/intercepts pointer events/.test(String(e?.message))) return 'something lies over it';
	return said;
}

/**
 * Brings what a scene said is there into its next picture: to the middle
 * of what it scrolls in, unless all of it shows already. What is too
 * tall for that (a whole list) is left where it is while any of it shows.
 */
const intoView = (found) =>
	found.evaluate(
		(el) =>
			new Promise((done) => {
				new IntersectionObserver(([entry], observer) => {
					observer.disconnect();
					const tall = entry.boundingClientRect.height > innerHeight / 2;
					if (tall ? entry.intersectionRatio === 0 : entry.intersectionRatio < 1)
						el.scrollIntoView({
							block: tall ? 'start' : 'center',
							inline: 'nearest',
							behavior: 'instant'
						});
					done();
				}).observe(el);
			})
	);

/**
 * Moves fingers over what `at` shows, in a few moves as a hand makes them.
 * `fingers` says where they are, from its box and how much of the way is
 * done (0 to 1).
 */
async function touchOver(page, at, fingers, timeout) {
	const box = await at.boundingBox({ timeout });
	if (!box) throw new Error('it has no place on the page');
	const points = (moved) =>
		fingers(box, moved).map(({ x, y }, id) => ({ x: Math.round(x), y: Math.round(y), id }));
	// NOTE: what has only just been drawn hears no touch before its second frame
	await page.evaluate(
		() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))
	);
	const touch = await page.context().newCDPSession(page);
	try {
		await touch.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: points(0) });
		for (const moved of [0.25, 0.5, 0.75, 1])
			await touch.send('Input.dispatchTouchEvent', {
				type: 'touchMove',
				touchPoints: points(moved)
			});
		await touch.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
	} finally {
		await touch.detach();
	}
}

/**
 * A finger across the middle, to the left or the right: half the width,
 * at most 200 CSS pixels.
 */
const swipe = (to) => (box, moved) => {
	const reach = Math.min(box.width / 2, 200) * (to === 'left' ? -1 : 1);
	return [{ x: box.x + box.width / 2 + reach * (moved - 0.5), y: box.y + box.height / 2 }];
};

/**
 * Two fingers level with each other about the middle: from a tenth of the
 * width between them to four tenths (`out`), or back (`in`).
 */
const pinch = (to) => (box, moved) => {
	const apart = box.width * (0.1 + 0.3 * (to === 'out' ? moved : 1 - moved));
	const middle = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
	return [-0.5, 0.5].map((side) => ({ x: middle.x + side * apart, y: middle.y }));
};

/** Does a step; why it could not be done, or nothing. */
async function act(page, step) {
	const timeout = STEP_MS;
	// NOTE: only what is shown: a step acts on the one thing its selector shows
	const at = step.target && page.locator(step.target).filter({ visible: true });
	try {
		if (step.kind === 'click') await at.click({ timeout });
		else if (step.kind === 'menu') await at.click({ button: 'right', timeout });
		else if (step.kind === 'hover') await at.hover({ timeout });
		else if (step.kind === 'swipe') await touchOver(page, at, swipe(step.to), timeout);
		else if (step.kind === 'pinch') await touchOver(page, at, pinch(step.to), timeout);
		else if (step.kind === 'back') await page.goBack({ timeout });
		else if (step.kind === 'fill') await at.fill(step.text, { timeout });
		else if (step.kind === 'press') await page.keyboard.press(step.key);
		else if (step.kind === 'pause') await page.waitForTimeout(DRAFT_WAIT_MS);
		else if (step.kind === 'wait') await at.first().waitFor({ timeout: WAIT_MS });
		else if (step.kind === 'gone') await at.first().waitFor({ state: 'hidden', timeout });
		else if (step.kind === 'see') {
			const found = (
				step.text === undefined ? at : at.filter({ hasText: wordsOf(step.text) })
			).first();
			await found.waitFor({ timeout });
			await intoView(found);
		}
	} catch (e) {
		return why(page, step, e);
	}
}

/** Says how a picture or a step went, with what was found. */
function report(s, job, what, found, off = '') {
	failed += found.length;
	console.log(
		`${found.length ? 'FAIL' : 'ok  '} ${s.name} ${s.width}×${s.height} ${job.name}${what}${off}`
	);
	// NOTE: a line quotes the page, and a made key's page shows its secret
	for (const line of found) console.log(`       ${unsecret(line)}`);
}

/**
 * A picture, with the checks every picture gets. `part` is its number and
 * name in a sequence (null for a page's only one); the `last` one of a
 * session's page has a key that may not reply type into the composer.
 */
async function shot(s, job, part, last) {
	const { page, width, height, key } = s;
	const chat = isChat(job.path);
	await settled(page);
	const found = await problems(page, chat, s.landscape);
	if (s.pc) found.push(...(await wideTables(page)));
	// NOTE: a taller window shows all of what scrolls; the checks were made at the viewport's own size
	let more = args.full ? await hidden(page) : 0;
	if (more > 0) {
		await page.setViewportSize({ width, height: Math.min(height + more, MAX_FULL_HEIGHT) });
		await page.waitForTimeout(300);
		// NOTE: a dialog with a height of its own shows no more in a taller window
		if ((await hidden(page)) >= more) {
			await page.setViewportSize({ width, height });
			await page.waitForTimeout(300);
			more = 0;
		}
	}
	await page.screenshot({ path: join(args.out, shotFile(s.name, job.label, part, job.suffix)) });
	if (more > 0) await page.setViewportSize({ width, height });
	let off = '';
	if (key) {
		const denied = await deniedControls(page);
		if (key.owner) found.push(...denied.map((why) => `off for an owner: ${why}`));
		else off = `  ${denied.length} off${codes(denied)}`;
		if (last && !key.replies && chat) {
			s.typing = true;
			await page.click('.cm-content');
			await page.keyboard.type('typed by the sweep');
			await page.waitForTimeout(DRAFT_WAIT_MS);
			s.typing = false;
		}
	}
	await Promise.allSettled(s.comparing.splice(0));
	found.push(...s.errors.splice(0));
	report(s, job, part ? `  ${part.n} ${part.name}` : '', found, off);
}

/** Opens a job's page, does its steps and takes its pictures. */
async function visit(s, job) {
	const { page } = s;
	if (!(await inSight(s.key, job.path))) {
		console.log(
			`skip ${s.name} ${s.width}×${s.height} ${job.name}  its session is in no workspace of ${job.as}`
		);
		return;
	}
	// NOTE: a picture of a step that failed last time would outlive the mistake
	const stale = new RegExp(`^${s.name}-${job.label}-\\d+-failed${job.suffix}\\.png$`);
	for (const file of readdirSync(args.out)) if (stale.test(file)) rmSync(join(args.out, file));
	// NOTE: a goto that only changes the hash does not load; go through a blank page
	await page.goto('about:blank');
	await page.goto(base + job.path);
	await page.waitForSelector(isChat(job.path) ? '.cm-content' : 'main');
	await page.waitForTimeout(1500);
	let shots = 0;
	for (const [at, step] of job.steps.entries()) {
		if (step.kind === 'shot') {
			await shot(s, job, { n: ++shots, name: step.name }, at === job.steps.length - 1);
			continue;
		}
		const wrong = await act(page, step);
		if (!wrong) continue;
		const file = join(
			args.out,
			shotFile(s.name, job.label, { n: shots + 1, name: 'failed' }, job.suffix)
		);
		await page.screenshot({ path: file });
		await Promise.allSettled(s.comparing.splice(0));
		report(s, job, `  step ${at + 1} of ${job.steps.length}, \`${step.line}\``, [
			`${wrong}; the page as it was: ${file}`,
			...s.errors.splice(0)
		]);
		return;
	}
	if (job.steps.at(-1)?.kind !== 'shot')
		await shot(s, job, shots ? { n: shots + 1, name: 'end' } : null, true);
}

/**
 * Refuses steps on a rig whose settings they cannot type with, and says
 * which settings of its own the pictures of this rig are taken with.
 */
async function settingsFit(all) {
	const res = await api('settings').catch(() => null);
	const values = res?.ok ? (await res.json().catch(() => null))?.values : null;
	if (!values) return;
	const vim = vimKeys(values);
	const taken = only ?? Object.keys(VIEWPORTS);
	const typed = all.filter((job) => job.own).flatMap((job) => job.viewports);
	const at = taken.filter((name) => typed.includes(name) && vimAt(vim, VIEWPORTS[name][3]));
	if (at.length) {
		const checkout = resolve(import.meta.dirname, '../..');
		throw new Refused(
			`Steps press keys and type as the default settings take them, and on this rig Vim keys are on at ${at.join(', ')} (composer.vim: ${vim}${vim === 'auto' ? ', on where there is a mouse' : ''}): set by \`just rig prefs\` or in Settings › Composer, and kept over a restart. Where nobody looks at this rig: \`just rig down\`, then \`up\`, starts it without. Else a second rig beside it: \`CCDASH_RIG_DIR=${checkout}/target/rig-check just rig up\`, then \`just rig shot …\` and at the end \`just rig down\` with the same variable.`
		);
	}
	let fresh = {};
	try {
		fresh = asSet(JSON.parse(readFileSync(join(args.rig, 'settings.fresh'), 'utf8')));
	} catch {
		// NOTE: a rig from before the file: everything set is named
	}
	const own = Object.keys(since(setHere(values), fresh));
	if (own.length)
		console.log(
			`note: this rig has settings of its own (${named(own)}): the pictures are taken with them`
		);
}

async function sweep() {
	const all = jobs();
	const steps = all.some((job) => job.own);
	({ base, token } = where(steps));
	if (args.rig !== undefined) await settingsFit(all);
	if (!process.env.PLAYWRIGHT_CORE)
		throw new Refused('PLAYWRIGHT_CORE is not set: see docs/development.md, "Viewports".');
	const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE);
	mkdirSync(args.out, { recursive: true });
	browser = await chromium.launch();
	for (const name of only ?? Object.keys(VIEWPORTS)) {
		/** The page of the jobs without steps: signed in once for the viewport. */
		let pages;
		try {
			for (const job of all.filter((job) => job.viewports.includes(name))) {
				if (!job.own) {
					await visit((pages ??= await open(name, job)), job);
					continue;
				}
				const s = await open(name, job);
				try {
					await visit(s, job);
				} finally {
					await close(s);
				}
			}
		} finally {
			if (pages) await close(pages);
		}
	}
}

if (args.scenes) {
	try {
		listScenes();
	} catch (e) {
		console.error(e.message);
		process.exit(2);
	}
	process.exit(0);
}
let refused;
try {
	await sweep();
} catch (e) {
	if (!(e instanceof Refused)) throw e;
	refused = e.message;
} finally {
	await browser?.close();
	for (const key of shared.values()) await revoke(key.id);
}
if (refused) {
	console.error(refused);
	process.exit(2);
}
console.log(
	failed ? `${failed} problems; screenshots in ${args.out}` : `All fine; screenshots in ${args.out}`
);
process.exit(failed ? 1 : 0);
