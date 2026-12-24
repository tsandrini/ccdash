// The registry's words in the panel: a removal's date and notes, a
// request's line and answers, the directories New project offers.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	candidates,
	checkName,
	hostWith,
	machinesText,
	removalText,
	removedOn,
	requestAnswers,
	requestLine,
	standingOf
} from './project-registry.ts';

const at = (y: number, m: number, d: number) => new Date(y, m - 1, d, 12).getTime();
const now = at(2026, 12, 20);

test('a removal is dated by its day, with the year once it is another', () => {
	assert.equal(removedOn(at(2026, 12, 12), now), '12 Dec');
	assert.equal(removedOn(at(2025, 3, 2), now), '2 Mar 2025');
	assert.equal(
		removalText(at(2026, 12, 12), 14, now),
		'removed on 12 Dec (14 notes archived then)'
	);
	assert.equal(removalText(at(2026, 12, 12), 1, now), 'removed on 12 Dec (1 note archived then)');
	assert.equal(removalText(at(2026, 12, 12), 0, now), 'removed on 12 Dec');
});

test('a request reads as a sentence around the name', () => {
	assert.deepEqual(requestLine({ kind: 'add', removed_at: null, notes: 0 }, now), [
		'Claude wants to add the project',
		' to ccdash'
	]);
	assert.deepEqual(requestLine({ kind: 'restore', removed_at: at(2026, 12, 12), notes: 14 }, now), [
		'Claude wants to restore',
		', removed on 12 Dec (14 notes archived then)'
	]);
	assert.deepEqual(requestLine({ kind: 'restore', removed_at: null, notes: 0 }, now), [
		'Claude wants to restore',
		''
	]);
	assert.deepEqual(requestLine({ kind: 'create', removed_at: null, notes: 0 }, now, 'desk'), [
		'Claude wants to make a new project',
		' on desk: a new directory with an empty git repository'
	]);
	// NOTE: a session the panel does not hold (it ended): no machine to name
	assert.deepEqual(requestLine({ kind: 'create', removed_at: null, notes: 0 }, now), [
		'Claude wants to make a new project',
		': a new directory with an empty git repository'
	]);
});

test('the answers are the hub’s: allow, the project answer, deny', () => {
	assert.deepEqual(
		requestAnswers('add', 0).map((a) => [a.label, a.answer]),
		[
			['Add', { action: 'allow' }],
			['Add as private', { action: 'project', private: true }],
			['Refuse', { action: 'deny' }]
		]
	);
	assert.deepEqual(
		requestAnswers('restore', 14).map((a) => [a.label, a.answer]),
		[
			['Restore with its notes', { action: 'allow' }],
			['Restore without', { action: 'project', notes: false }],
			['Refuse', { action: 'deny' }]
		]
	);
	// NOTE: nothing was archived: there is no "with" and "without"
	assert.deepEqual(
		requestAnswers('restore', 0).map((a) => a.label),
		['Restore', 'Refuse']
	);
	assert.deepEqual(
		requestAnswers('create', 0).map((a) => [a.label, a.answer]),
		[
			['Make', { action: 'allow' }],
			['Make as private', { action: 'project', private: true }],
			['Refuse', { action: 'deny' }]
		]
	);
	for (const kind of ['add', 'restore', 'create'] as const) {
		assert.equal(requestAnswers(kind, 3).filter((a) => a.main).length, 1);
	}
});

test('New project offers the directories that are no project', () => {
	const offered = candidates(
		[
			{ name: 'billing', standing: 'listed' },
			{ name: 'cv', standing: 'none' },
			{ name: 'old', standing: 'removed' },
			{ name: 'older', standing: 'removed' }
		],
		[{ name: 'old', removed_at: at(2026, 12, 12), notes: 2 }],
		now
	);
	assert.deepEqual(offered, [
		{ value: 'cv', label: 'cv', hint: undefined },
		{ value: 'old', label: 'old', hint: 'removed on 12 Dec (2 notes archived then): restore' },
		// NOTE: removed, yet out of what the page loaded (another scope)
		{ value: 'older', label: 'older', hint: 'removed: restore' }
	]);
});

test('a name stands as the loaded projects say', () => {
	const removed = [{ name: 'old', removed_at: 1, notes: 0 }];
	assert.equal(standingOf('billing', [null, 'billing'], removed), 'listed');
	assert.equal(standingOf('old', [null, 'billing'], removed), 'removed');
	assert.equal(standingOf('cv', [null, 'billing'], removed), 'none');
});

test('a new project takes no name the workspace has', () => {
	const taken = [
		{ name: 'billing', standing: 'listed' as const, hosts: ['navi', 'desk'] },
		// NOTE: a project no connected machine has a directory of
		{ name: 'archive', standing: 'listed' as const, hosts: [] },
		{ name: 'old', standing: 'removed' as const, hosts: ['desk'] },
		{ name: 'gone', standing: 'removed' as const, hosts: [] },
		{ name: 'cv', standing: 'none' as const, hosts: ['navi', 'desk'] }
	];
	assert.deepEqual(checkName('', taken), { kind: 'empty' });
	assert.deepEqual(checkName('   ', taken), { kind: 'empty' });
	for (const odd of ['.git', '-x', 'a b', 'a/b', 'x'.repeat(101)]) {
		assert.deepEqual(checkName(odd, taken), { kind: 'invalid' }, odd);
	}
	assert.deepEqual(checkName('billing', taken), { kind: 'listed' });
	assert.deepEqual(checkName(' archive ', taken), { kind: 'listed' });
	assert.deepEqual(checkName('old', taken), { kind: 'removed', hosts: ['desk'] });
	assert.deepEqual(checkName('gone', taken), { kind: 'removed', hosts: [] });
	assert.deepEqual(checkName('cv', taken), { kind: 'directory', hosts: ['navi', 'desk'] });
	assert.deepEqual(checkName('fresh', taken), { kind: 'free' });
	// NOTE: names are the directories': another case is another name
	assert.deepEqual(checkName('Billing', taken), { kind: 'free' });
	// the names not known yet: the hub has the last word on making it
	assert.deepEqual(checkName('billing', []), { kind: 'free' });
});

test('an existing directory is opened on a machine that has it', () => {
	assert.equal(hostWith(['navi', 'desk'], 'desk'), 'desk');
	assert.equal(hostWith(['navi', 'desk'], 'pupi'), 'navi');
	assert.equal(hostWith([], 'pupi'), 'pupi');
	assert.equal(machinesText(['navi']), 'navi');
	assert.equal(machinesText(['navi', 'desk']), 'navi and desk');
	assert.equal(machinesText(['navi', 'desk', 'pupi']), 'navi, desk and pupi');
});
