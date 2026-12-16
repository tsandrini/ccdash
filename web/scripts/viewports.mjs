// The viewport sweep: opens the panel's main pages on a running demo hub
// (`ccdash demo`) at the sizes ccdash is used at, checks each for what
// breaks first on a small screen, and writes a screenshot of every page.
//
//   node web/scripts/viewports.mjs [--base http://127.0.0.1:7840] [--out DIR] [--only phone-small,laptop]
//                                  [--route /projects]… [--full] [--as read-only|sessions:read,…]
//
// With `--route` (repeatable) it opens those pages instead of the main
// ones: any hub will do then (`just rig shot`), not only the demo. With
// `--full` a screenshot is of the whole page, however far it scrolls (a
// settings page is longer than a screen); the checks are still made at
// the viewport's own size. With `--as` the panel is signed in with a key
// of that preset (`owner`, `read-only`) or of those permissions (codes
// with commas between), made for the sweep with `--token` and revoked
// after it: the pages as such a key sees them. A request the
// hub refuses for a missing permission and an error on the console are
// problems then (the panel must not ask for what its token may not do),
// so is a control switched off for an owner, and a key that may not reply
// types into a session's composer, which must send nothing. Each page's
// line says how many controls are off for the key, and for which codes.
//
// Needs `PLAYWRIGHT_CORE` (the playwright-core package directory) and
// `PLAYWRIGHT_BROWSERS_PATH`; docs/development.md has the Nix lines.
// Exits 1 when a check fails.

import { mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { parseArgs } from 'node:util';

/** Width × height in CSS pixels, the device pixel ratio, touch. */
const VIEWPORTS = {
	'phone-small': [360, 740, 3, true],
	phone: [412, 915, 2.6, true],
	'phone-landscape': [740, 360, 3, true],
	tablet: [800, 1280, 2, true],
	laptop: [1920, 1080, 1, false],
	'desktop-4k': [2560, 1440, 1.5, false]
};

/** The demo's sessions on the owner's turn and at work, which adds Stop (`src/demo/script.rs`). */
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

const { values: args } = parseArgs({
	options: {
		base: { type: 'string', default: 'http://127.0.0.1:7840' },
		out: { type: 'string', default: 'viewports' },
		only: { type: 'string' },
		route: { type: 'string', multiple: true },
		full: { type: 'boolean', default: false },
		as: { type: 'string' },
		token: { type: 'string', default: 'demo' }
	}
});

if (!process.env.PLAYWRIGHT_CORE) {
	console.error('PLAYWRIGHT_CORE is not set: see docs/development.md, "Viewports".');
	process.exit(2);
}
const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE);

/** A route's name in its screenshot's file: `/sessions/past?q=x` is `sessions-past-q-x`. */
const label = (route) => route.replace(/[^a-z0-9]+/gi, '-').replace(/^-|-$/g, '') || 'now';
const notRoutes = (args.route ?? []).filter((route) => !route.startsWith('/'));
if (notRoutes.length) {
	console.error(`A route starts with "/": ${notRoutes.join(', ')}.`);
	process.exit(2);
}
const pages = args.route?.map((route) => [label(route), route]) ?? PAGES;
/** A session's page, with the chat and the composer. */
const isChat = (path) => /^\/sessions\/[0-9a-f-]{36}/.test(path);

const wanted = args.only?.split(',') ?? Object.keys(VIEWPORTS);
const unknown = wanted.filter((name) => !VIEWPORTS[name]);
if (unknown.length) {
	console.error(
		`Unknown viewport ${unknown.join(', ')}; there are ${Object.keys(VIEWPORTS).join(', ')}.`
	);
	process.exit(2);
}
mkdirSync(args.out, { recursive: true });

/** What is wrong with the page as it stands; empty when nothing is. */
async function problems(page, chat, landscape) {
	const found = await page.evaluate(() => {
		const out = [];
		const root = document.documentElement;
		if (root.scrollWidth > innerWidth)
			out.push(`the page is ${root.scrollWidth - innerWidth}px wider than the screen`);
		for (const el of document.querySelectorAll(
			'main button, main a, header button, footer button'
		)) {
			const box = el.getBoundingClientRect();
			if (!box.width || !box.height) continue;
			// NOTE: inside a scrolling strip (quick replies, a table) is not off the screen
			let strip = false;
			for (let up = el.parentElement; up && !strip; up = up.parentElement)
				strip = /auto|scroll/.test(getComputedStyle(up).overflowX);
			if (!strip && box.right > innerWidth + 1)
				out.push(
					`"${(el.getAttribute('aria-label') ?? el.textContent).trim().slice(0, 30)}" runs off the right edge`
				);
		}
		return out;
	});
	if (!chat) return found;
	const session = await page.evaluate(() => {
		const footer = document.querySelector('footer');
		const tabs = document.querySelector('[role=tablist]');
		if (!footer || !tabs) return null;
		const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
		return {
			bar: (footer.querySelector('[data-composer-bar]')?.getBoundingClientRect().height ?? 0) / rem,
			chat: (footer.getBoundingClientRect().top - tabs.getBoundingClientRect().bottom) / innerHeight
		};
	});
	if (!session) return [...found, 'the session page has no composer'];
	if (!session.bar || session.bar > MAX_BAR_REM)
		found.push(`the composer's buttons take ${session.bar.toFixed(1)} rem: more than one row`);
	const least = landscape ? MIN_CHAT_SHARE_LANDSCAPE : MIN_CHAT_SHARE;
	if (session.chat < least)
		found.push(
			`the chat has ${Math.round(session.chat * 100)}% of the height, under ${least * 100}%`
		);
	return found;
}

/** The reason of every control the page shows switched off for its token (`data-denied`). */
const deniedControls = (page) =>
	page.evaluate(() =>
		[...document.querySelectorAll('[data-denied]')]
			.filter((el) => el.getBoundingClientRect().width)
			.map((el) => el.getAttribute('title') ?? '')
	);
/** The codes a page's denied controls name, each with its count: ` (sessions:reply ×3)`. */
function codes(denied) {
	const count = new Map();
	for (const why of denied) {
		const code = why.match(/missing (\S+)$/)?.[1] ?? 'no reason given';
		count.set(code, (count.get(code) ?? 0) + 1);
	}
	const each = [...count].map(([code, n]) => `${code} ×${n}`);
	return each.length ? ` (${each.join(', ')})` : '';
}

/** The hub's API as `--token`. */
const api = (path, init = {}) =>
	fetch(`${args.base}/api/v1/${path}`, {
		...init,
		headers: { Authorization: `Bearer ${args.token}`, 'Content-Type': 'application/json' }
	});
/** With `--as`: the key the panel is signed in with, for a day at most. */
let key = null;
if (args.as) {
	/** A code has a colon, a preset has none. */
	const grant = args.as.includes(':') ? { codes: args.as.split(',') } : { preset: args.as };
	const made = await api('tokens', {
		method: 'POST',
		body: JSON.stringify({
			label: `shots as ${args.as}`,
			kind: 'key',
			expires_in_days: 1,
			...grant
		})
	}).catch((e) => ({ ok: false, status: 0, text: async () => String(e) }));
	if (!made.ok) {
		console.error(`No ${args.as} key from ${args.base}: ${made.status} ${await made.text()}`);
		process.exit(2);
	}
	const { token, secret } = await made.json();
	const owner = args.as === 'owner';
	key = { id: token.id, secret, owner, replies: owner || args.as.includes('sessions:reply') };
}
const signedIn = key?.secret ?? args.token;
const suffix = args.as ? `-as-${label(args.as)}` : '';

const browser = await chromium.launch();
let failed = 0;
try {
	for (const name of wanted) {
		const [width, height, deviceScaleFactor, touch] = VIEWPORTS[name];
		const context = await browser.newContext({
			viewport: { width, height },
			screen: { width, height },
			deviceScaleFactor,
			isMobile: touch,
			hasTouch: touch
		});
		const page = await context.newPage();
		const errors = [];
		/** While a key that may not reply types into the composer. */
		let typing = false;
		page.on('pageerror', (e) => errors.push(String(e)));
		if (key) {
			page.on('response', (res) => {
				if (res.status() === 403)
					errors.push(`refused (403): ${res.request().method()} ${new URL(res.url()).pathname}`);
			});
			page.on('console', (msg) => {
				// NOTE: the browser's own line for a failed request; a refusal is counted above
				if (msg.type() === 'error' && !msg.text().startsWith('Failed to load resource'))
					errors.push(`console: ${msg.text().slice(0, 120)}`);
			});
			page.on('request', (req) => {
				if (typing && req.method() !== 'GET')
					errors.push(`sent while typing: ${req.method()} ${new URL(req.url()).pathname}`);
			});
		}
		try {
			await page.goto(`${args.base}/#token=${signedIn}`);
			await page.waitForSelector('main');
		} catch {
			console.error(
				`No panel answers at ${args.base}: start \`ccdash demo\` or a rig first, or pass --base.`
			);
			await browser.close();
			process.exit(2);
		}
		for (const [label, path] of pages) {
			// NOTE: a goto that only changes the hash does not load; go through a blank page
			await page.goto('about:blank');
			await page.goto(args.base + path);
			await page.waitForSelector(isChat(path) ? '.cm-content' : 'main');
			await page.waitForTimeout(1500);
			const found = await problems(page, isChat(path), width > height && touch);
			// NOTE: the page scrolls inside `main`, not the window: a taller window shows all of it
			const more = args.full
				? await page.evaluate(() => {
						const main = document.querySelector('main');
						return main ? main.scrollHeight - main.clientHeight : 0;
					})
				: 0;
			if (more > 0) {
				await page.setViewportSize({ width, height: Math.min(height + more, MAX_FULL_HEIGHT) });
				await page.waitForTimeout(300);
			}
			await page.screenshot({ path: join(args.out, `${name}-${label}${suffix}.png`) });
			if (more > 0) await page.setViewportSize({ width, height });
			let off = '';
			if (key) {
				const denied = await deniedControls(page);
				if (key.owner) found.push(...denied.map((why) => `off for an owner: ${why}`));
				else off = `  ${denied.length} off${codes(denied)}`;
				if (!key.replies && isChat(path)) {
					typing = true;
					await page.click('.cm-content');
					await page.keyboard.type('typed by the sweep');
					await page.waitForTimeout(DRAFT_WAIT_MS);
					typing = false;
				}
			}
			found.push(...errors.splice(0));
			failed += found.length;
			console.log(`${found.length ? 'FAIL' : 'ok  '} ${name} ${width}×${height} ${path}${off}`);
			for (const line of found) console.log(`       ${line}`);
		}
		await context.close();
	}
} finally {
	await browser.close();
	if (key) await api(`tokens/${key.id}`, { method: 'DELETE' }).catch(() => {});
}
console.log(
	failed ? `${failed} problems; screenshots in ${args.out}` : `All fine; screenshots in ${args.out}`
);
process.exit(failed ? 1 : 0);
