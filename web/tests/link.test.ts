// A machine's line when its collector and the hub differ in protocol
// numbers, or the hub turned it away.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isRefused, protocolLine, refusedWord, unknownKeysLine } from '../src/lib/link.ts';

const hub = { protocol: 30, min_collector: 29 };
const refused = (protocol: number) => ({ at: 1, protocol, reason: 'why' });

test('the numbers are named only when they differ and both are known', () => {
	assert.equal(protocolLine({ connected: true, protocol: 30, refused: null }, hub), null);
	assert.equal(
		protocolLine({ connected: true, protocol: 29, refused: null }, hub),
		'collector 29, hub 30'
	);
	assert.equal(
		protocolLine({ connected: true, protocol: 31, refused: null }, hub),
		'collector 31, hub 30'
	);
	assert.equal(protocolLine({ connected: true, protocol: null, refused: null }, hub), null);
	assert.equal(protocolLine({ connected: true, protocol: 29, refused: null }, null), null);
	assert.equal(
		protocolLine(
			{ connected: true, protocol: 29, refused: null },
			{ protocol: 0, min_collector: 0 }
		),
		null
	);
});

test('a collector below what the hub serves is outdated, not off', () => {
	const old = { connected: false, protocol: 28, refused: refused(28) };
	assert.ok(isRefused(old));
	assert.equal(refusedWord(old, hub), 'outdated');
	assert.equal(protocolLine(old, hub), 'collector 28, hub 30');
	// turned away for another reason (its name), at a number the hub serves
	const named = { connected: false, protocol: 30, refused: refused(30) };
	assert.equal(refusedWord(named, hub), 'refused');
	assert.equal(protocolLine(named, hub), null);
	// welcomed since, or never refused
	assert.ok(!isRefused({ connected: true, protocol: 30, refused: null }));
	assert.ok(!isRefused({ connected: false, protocol: 30, refused: null }));
});

test('unknown keys are named with the command that checks them', () => {
	assert.equal(unknownKeysLine([], 'hub'), null);
	assert.equal(unknownKeysLine(undefined, 'hub'), null);
	const one = unknownKeysLine(['http.lisen'], 'hub')!;
	assert.match(one.before, /holds a key the hub does not know and ignores: http\.lisen\./);
	// the command is a part of its own: a page sets it as code, no marks around it
	assert.equal(one.command, 'ccdash config check hub <file>');
	assert.equal(one.after, 'names it.');
	const two = unknownKeysLine(['hub.tokn', 'shels'], 'collector')!;
	assert.match(
		two.before,
		/holds 2 keys the collector does not know and ignores: hub\.tokn, shels\./
	);
	assert.equal(two.command, 'ccdash config check collector <file>');
	assert.equal(two.after, 'names them.');
	assert.doesNotMatch(Object.values(two).join(' '), /`/);
});
