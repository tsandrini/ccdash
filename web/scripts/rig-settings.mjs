// The settings of a rig, for `scripts/rig.sh`:
//
//   node web/scripts/rig-settings.mjs kept URL TOKEN [FRESH]   the settings set on that hub, as JSON; with the file
//                                                              FRESH (what `kept` printed at its start): set since
//   node web/scripts/rig-settings.mjs back URL TOKEN FILE      sets the JSON of FILE there again (after a restart)
//   node web/scripts/rig-settings.mjs prefs URL TOKEN          brings the looks and the editor set on another hub
//
// URL and TOKEN are the rig's (its token is well known, no secret). The
// other hub of `prefs` is `CCDASH_HUB`, read with the key `CCDASH_KEY`:
// both from the environment, the key never an argument. Neither the key
// nor a value (a vimrc) is ever printed: keys of settings, a host, a
// status, an error's code. A file that is missing, empty or not such
// JSON counts as holding nothing. A setting the rig's hub does not take
// (another version's) is left out with a line. Exits 1 when a hub does
// not answer or a write did not land, 2 on a usage error. `prefs.ts` has
// what is kept and what is brought.

import { readFileSync } from 'node:fs';
import { asSet, named, prefsOf, setHere, since, vimAt } from './prefs.ts';

class Failed extends Error {}

const [cmd, url, token, file] = process.argv.slice(2);

/** The settings a file holds; none when it cannot be read as such. */
function held(path) {
	try {
		return asSet(JSON.parse(readFileSync(path, 'utf8')));
	} catch {
		return {};
	}
}

/** The settings of the hub at `base`, as `key` may read them. */
async function values(base, key, what) {
	let res;
	try {
		res = await fetch(`${base.replace(/\/+$/, '')}/api/v1/settings`, {
			headers: { Authorization: `Bearer ${key}` },
			signal: AbortSignal.timeout(10_000)
		});
	} catch (e) {
		// NOTE: a code, never the error's own words: they can quote the header, and the key in it
		const why = e.cause?.code ?? (e.name === 'TimeoutError' ? 'nothing in 10 s' : 'no connection');
		throw new Failed(`${what} does not answer (${why})`);
	}
	if (!res.ok) throw new Failed(`${what} answers ${res.status} to a read of its settings`);
	const body = await res.json().catch(() => null);
	if (!body || typeof body.values !== 'object' || body.values === null)
		throw new Failed(`${what} answers something that is not its settings`);
	return body.values;
}

/**
 * Sets each of `set` on the rig: the keys it took and the ones that did
 * not land, with a line for those and one for what this hub does not know.
 */
async function put(set) {
	const taken = [];
	const unknown = [];
	const lost = [];
	for (const [key, value] of Object.entries(set)) {
		const res = await fetch(`${url}/api/v1/settings/${encodeURIComponent(key)}`, {
			method: 'PUT',
			headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
			body: JSON.stringify({ value }),
			signal: AbortSignal.timeout(10_000)
		}).catch(() => null);
		if (res?.ok) taken.push(key);
		else if (res && [400, 404, 422].includes(res.status)) unknown.push(key);
		else lost.push(key);
	}
	if (unknown.length) console.log(`rig: not set, this hub does not take them: ${named(unknown)}`);
	if (lost.length) console.log(`rig: not set, the rig did not take the write: ${named(lost)}`);
	return { taken, lost };
}

/** The other hub of `prefs`: its address, its host for a line, its key. */
function other() {
	const { CCDASH_HUB: hub, CCDASH_KEY: key } = process.env;
	if (!hub || !key) {
		console.error(
			'rig: prefs brings the looks and the editor set on another hub: CCDASH_HUB is its address, CCDASH_KEY a key that reads its settings, both in the environment'
		);
		process.exit(2);
	}
	if (!URL.canParse(hub)) throw new Failed('CCDASH_HUB is not an address (https://…)');
	const at = new URL(hub);
	if (at.username || at.password)
		throw new Failed('CCDASH_HUB carries a name or a password: the key goes in CCDASH_KEY');
	if (/[^\x21-\x7e]/.test(key))
		throw new Failed('CCDASH_KEY has a character no key has (a space, a line end)');
	return { base: at.origin + at.pathname, host: at.host, key };
}

async function main() {
	if (!url || !token || !['kept', 'back', 'prefs'].includes(cmd) || (cmd === 'back' && !file)) {
		console.error(
			'rig-settings.mjs kept URL TOKEN [FRESH] | back URL TOKEN FILE | prefs URL TOKEN'
		);
		process.exit(2);
	}
	if (cmd === 'kept') {
		const set = setHere(await values(url, token, 'the rig'));
		process.stdout.write(JSON.stringify(since(set, file ? held(file) : {})));
		return;
	}
	if (cmd === 'back') {
		const { taken, lost } = await put(held(file));
		if (taken.length)
			console.log(
				`rig: ${taken.length} of its settings kept over the restart (${named(taken)}); just rig down, then up, starts without them`
			);
		if (lost.length) process.exit(1);
		return;
	}
	const { base, host, key } = other();
	const theirs = prefsOf(setHere(await values(base, key, host)));
	const wanted = Object.keys(theirs).length;
	if (!wanted) {
		console.log(`rig: ${host} has none of its looks or its editor set: nothing to bring`);
		return;
	}
	const { taken } = await put(theirs);
	if (!taken.length)
		throw new Failed(`none of the ${wanted} settings of ${host} could be set here`);
	// NOTE: at a viewport with a mouse, where `auto` is on too
	const vim = taken.includes('composer.vim') && vimAt(String(theirs['composer.vim']), false);
	console.log(
		`rig: the looks and the editor of ${host} are set here (${named(taken, 8)}); a restart keeps them${
			vim ? ', and with Vim keys on, steps and scenes are for a second rig' : ''
		}`
	);
}

try {
	await main();
} catch (e) {
	if (!(e instanceof Failed)) throw e;
	console.error(`rig: ${e.message}`);
	process.exit(1);
}
