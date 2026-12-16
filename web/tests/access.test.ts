// What the panel takes a token to be allowed: nothing until the hub has
// said, then what its codes hold; and what switches a control off.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { offBecause, offFor, whoIs, whyHeld, whyNot } from '../src/lib/access.ts';
import type { Me } from '../src/lib/api/types.ts';

const key: Me = {
	kind: 'key',
	id: 7,
	label: 'CI',
	preset: 'read-only',
	codes: ['sessions:read', 'notes:read'],
	expires_at: null,
	workspaces: null
};

test('everything is off until the hub has said what the token may do', () => {
	assert.equal(whyNot(null, 'sessions:read'), 'The hub has not said yet what this device may do');
});

test('a missing permission is named as the hub names it in a refusal', () => {
	assert.equal(whyNot(key, 'sessions:read'), undefined);
	assert.equal(whyNot(key, 'sessions:stop'), 'This key may not do this: missing sessions:stop');
	const device: Me = { ...key, kind: 'device', preset: null };
	assert.equal(whyNot(device, 'notes:write'), 'This device may not do this: missing notes:write');
	assert.deepEqual(
		[whoIs(key), whoIs(device), whoIs(null)],
		['This key', 'This device', 'This device']
	);
});

test('a control that is off is disabled, with why as its tooltip', () => {
	assert.deepEqual(offFor(undefined), {});
	assert.deepEqual(offFor(undefined, 'Rename'), {});
	const why = whyNot(key, 'sessions:manage');
	assert.deepEqual(offFor(why), {
		disabled: true,
		title: 'This key may not do this: missing sessions:manage',
		'data-denied': ''
	});
	// an icon named by its title alone keeps that name
	assert.equal(offFor(why, 'Rename')['aria-label'], 'Rename');
	assert.equal('aria-label' in offFor(why, null), false);
});

test('a control off for what it acts on is no missing permission', () => {
	assert.deepEqual(offBecause(undefined), {});
	const off = offBecause('It has ended: renew it first');
	assert.deepEqual(off, { disabled: true, title: 'It has ended: renew it first', 'data-off': '' });
	// the sweep counts `data-denied`: a token that holds everything has none
	assert.equal('data-denied' in off, false);
});

test("what belongs to the whole hub is off for a token held to some workspaces, in the hub's words", () => {
	const what = 'change a setting that lists workspaces';
	assert.equal(whyHeld(null, what), undefined);
	assert.equal(whyHeld(key, what), undefined);
	assert.equal(
		whyHeld({ ...key, workspaces: ['acme'] }, what),
		'This key may not change a setting that lists workspaces: it sees only some workspaces'
	);
	// held to none it knows is held all the same
	assert.equal(
		whyHeld({ ...key, kind: 'device', workspaces: [] }, what),
		'This device may not change a setting that lists workspaces: it sees only some workspaces'
	);
});
