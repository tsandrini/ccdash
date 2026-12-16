// What the grant dialogs ask of the hub: a preset by its name or a set of
// its own, never a guess between the two; and that a caller is offered
// only what it holds itself.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { Permission } from '../api/types.ts';
import { PERMISSIONS, PRESETS } from '../permissions.ts';
import {
	grantBody,
	grantOf,
	grantProblem,
	lacking,
	OWN_SET,
	sameGrant,
	startingGrant,
	taken,
	whyNotGrant,
	type Grant
} from './grant.ts';

const codesOf = (name: string) => PRESETS.find((p) => p.name === name)!.codes;
const every = new Set(PERMISSIONS.map((p) => p.code));
/** A key that manages devices and reads them and the sessions. */
const three = new Set<Permission>(['devices:manage', 'devices:read', 'sessions:read']);

test('a token starts the dialog with the grant it holds', () => {
	const reader = { preset: 'read-only' as const, codes: codesOf('read-only') };
	assert.deepEqual(grantOf(reader), { choice: 'read-only', codes: codesOf('read-only') });
	const own = { preset: null, codes: ['sessions:read', 'notes:read'] as Permission[] };
	const grant = grantOf(own);
	assert.deepEqual(grant, { choice: OWN_SET, codes: ['sessions:read', 'notes:read'] });
	// a copy: picking in the dialog leaves the listed token as it is
	grant.codes.push('sessions:stop');
	assert.equal(own.codes.length, 2);
});

test('a request carries the preset when a preset is chosen, the codes otherwise', () => {
	const preset: Grant = { choice: 'read-only', codes: codesOf('read-only') };
	assert.deepEqual(grantBody(preset), { preset: 'read-only' });
	assert.deepEqual(grantBody({ choice: 'owner', codes: codesOf('owner') }), { preset: 'owner' });
	// the same permissions as a set stay as picked: no preset is guessed from them
	const set: Grant = { choice: OWN_SET, codes: codesOf('read-only') };
	assert.deepEqual(grantBody(set), { codes: codesOf('read-only') });
	assert.deepEqual(grantBody({ choice: OWN_SET, codes: ['sessions:read'] }), {
		codes: ['sessions:read']
	});
});

test('a caller is told what it lacks of what it means to grant', () => {
	assert.deepEqual(lacking(codesOf('owner'), every), []);
	assert.deepEqual(lacking(['sessions:read', 'sessions:stop', 'notes:read'], three), [
		'sessions:stop',
		'notes:read'
	]);
	assert.equal(whyNotGrant('This key', []), undefined);
	assert.equal(
		whyNotGrant('This key', ['sessions:stop']),
		'This key may not grant this: missing sessions:stop'
	);
	assert.equal(
		whyNotGrant('This device', lacking(['sessions:stop', 'notes:read'], three)),
		'This device may not grant this: missing sessions:stop, notes:read'
	);
});

test('a line on the page names some of what is missing and counts the rest', () => {
	const missing: Permission[] = ['sessions:stop', 'notes:read', 'notes:write', 'shells:use'];
	assert.equal(
		whyNotGrant('This key', missing, 2),
		'This key may not grant this: missing sessions:stop, notes:read and 2 more'
	);
	// one more is named rather than counted
	assert.equal(
		whyNotGrant('This key', missing, 3),
		'This key may not grant this: missing sessions:stop, notes:read, notes:write, shells:use'
	);
	assert.equal(whyNotGrant('This key', missing, 9), whyNotGrant('This key', missing));
	assert.equal(whyNotGrant('This key', [], 2), undefined);
});

test('a preset the caller does not hold in full is not what a new token starts with', () => {
	// an owner hands out either preset as it is
	assert.deepEqual(startingGrant('read-only', PRESETS, every), {
		choice: 'read-only',
		codes: codesOf('read-only')
	});
	assert.equal(startingGrant('owner', PRESETS, every).choice, 'owner');
	// with three codes: a set of what it holds of the preset
	assert.deepEqual(startingGrant('read-only', PRESETS, three), {
		choice: OWN_SET,
		codes: ['sessions:read', 'devices:read']
	});
	assert.deepEqual(startingGrant('owner', PRESETS, three), {
		choice: OWN_SET,
		codes: ['sessions:read', 'devices:read', 'devices:manage']
	});
	assert.deepEqual(startingGrant('owner', PRESETS, new Set()), { choice: OWN_SET, codes: [] });
	// neither preset is offered to it, and each says what is missing
	for (const preset of PRESETS) assert.ok(lacking(preset.codes, three).length > 0, preset.name);
});

test('a preset and a set are different grants, whatever they hold', () => {
	const reads = codesOf('read-only');
	assert.ok(sameGrant({ choice: 'read-only', codes: reads }, { choice: 'read-only', codes: [] }));
	assert.ok(!sameGrant({ choice: 'read-only', codes: reads }, { choice: OWN_SET, codes: reads }));
	assert.ok(!sameGrant({ choice: 'read-only', codes: reads }, { choice: 'owner', codes: reads }));
	const a: Grant = { choice: OWN_SET, codes: ['sessions:read', 'notes:read'] };
	assert.ok(sameGrant(a, { choice: OWN_SET, codes: ['notes:read', 'sessions:read'] }));
	assert.ok(!sameGrant(a, { choice: OWN_SET, codes: ['sessions:read'] }));
	assert.ok(!sameGrant(a, { choice: OWN_SET, codes: ['sessions:read', 'notes:write'] }));
});

test('what a change takes away is named, for the warning on the own token', () => {
	assert.deepEqual(taken(['sessions:read', 'devices:manage'], ['sessions:read']), [
		'devices:manage'
	]);
	assert.deepEqual(taken(codesOf('read-only'), codesOf('owner')), []);
	assert.equal(taken(codesOf('owner'), codesOf('read-only')).length, 18);
	assert.deepEqual(taken(['sessions:read'], ['sessions:read', 'notes:read']), []);
});

test('an empty set is not asked of the hub', () => {
	assert.equal(grantProblem({ choice: OWN_SET, codes: [] }), 'Pick at least one permission');
	assert.equal(grantProblem({ choice: OWN_SET, codes: ['sessions:read'] }), undefined);
	assert.equal(grantProblem({ choice: 'owner', codes: [] }), undefined);
});
