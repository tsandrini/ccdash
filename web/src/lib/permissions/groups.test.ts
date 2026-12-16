// Ported from the author's own ACL module.
//
// How the catalogue is grouped, made a tree and searched, how a selection
// is told from what is saved, and what a box over several permissions
// does when some of them cannot be picked.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { folded, hasWords, searchWords } from '../match.ts';
import { PERMISSIONS } from '../permissions.ts';
import {
	boxState,
	buildPermissionTree,
	groupByScope,
	groupPermissions,
	matchPermissions,
	namespaceOf,
	scopeOf,
	selectionDiff,
	toggled,
	walkTree
} from './groups.ts';

const perm = (code: string, description = '') => ({ code, description });

/** A catalogue with codes of three parts, which the hub's own has none of. */
const catalogue = [
	perm('sessions:read', 'See sessions'),
	perm('sessions:stop'),
	perm('workspace:units:read'),
	perm('workspace:units:write'),
	perm('workspace:config:read'),
	perm('workspace:read'),
	perm('notes:graph:read', 'Read the graph of notes')
];

/** What a search finds, as the picker asks. */
const found = (list: { code: string; description: string }[], query: string) => {
	const words = searchWords(query);
	return [...matchPermissions(list, (text) => hasWords(folded(text), words))];
};

test('permissions are grouped by resource, what is directly under it first', () => {
	const groups = groupPermissions(catalogue);
	assert.deepEqual(
		groups.map((g) => g.namespace),
		['sessions', 'workspace', 'notes']
	);
	const workspace = groups[1];
	assert.deepEqual(
		workspace.subGroups.map((s) => s.subNamespace),
		[null, 'units', 'config']
	);
	assert.deepEqual(
		workspace.permissions.map((p) => p.code),
		['workspace:read', 'workspace:units:read', 'workspace:units:write', 'workspace:config:read']
	);
	assert.deepEqual(groups[0].subGroups, [
		{ subNamespace: null, permissions: [catalogue[0], catalogue[1]] }
	]);
});

test('the tree opens a level per colon and puts branches before leaves', () => {
	const tree = buildPermissionTree(catalogue);
	assert.deepEqual(
		tree.map((n) => n.segment),
		['sessions', 'workspace', 'notes']
	);
	const workspace = tree[1];
	assert.deepEqual(
		workspace.children.map((n) => n.path),
		['workspace:units', 'workspace:config', 'workspace:read']
	);
	assert.equal(workspace.codes.length, 4);
	const units = workspace.children[0];
	assert.deepEqual(
		units.children.map((n) => n.segment),
		['read', 'write']
	);
	assert.equal(units.children[0].permission?.code, 'workspace:units:read');
	assert.equal(units.children[0].depth, 2);
	assert.equal(units.permission, null);
});

test('the tree is walked a node before what is under it', () => {
	const paths = [...walkTree(buildPermissionTree(catalogue))].map((n) => n.path);
	assert.deepEqual(paths.slice(2, 7), [
		'sessions:stop',
		'workspace',
		'workspace:units',
		'workspace:units:read',
		'workspace:units:write'
	]);
	assert.equal(paths.length, 13);
});

test("the hub's catalogue keeps its order, grouped and as a tree", () => {
	const codes = PERMISSIONS.map((p) => p.code);
	const groups = groupPermissions(PERMISSIONS);
	assert.deepEqual(
		groups.flatMap((g) => g.permissions.map((p) => p.code)),
		codes
	);
	assert.equal(groups[0].namespace, 'sessions');
	const tree = buildPermissionTree(PERMISSIONS);
	assert.deepEqual(
		tree.flatMap((root) => root.codes),
		codes
	);
	assert.deepEqual(
		tree.map((root) => root.segment),
		groups.map((g) => g.namespace)
	);
	// every permission is a leaf under its resource, and is there once
	const leaves = [...walkTree(tree)].filter((n) => n.permission);
	assert.deepEqual(
		leaves.map((n) => n.path),
		codes
	);
	assert.ok(leaves.every((n) => n.children.length === 0 && n.codes.length === 1));
});

test('a selection is told from what is saved among the given codes only', () => {
	const initial = new Set(['a', 'b']);
	const current = new Set(['b', 'c', 'z']);
	assert.deepEqual(selectionDiff(['a', 'b', 'c'], initial, current), { added: 1, removed: 1 });
	assert.equal(selectionDiff(['b'], initial, current), null);
	assert.deepEqual(selectionDiff(['z'], initial, current), { added: 1, removed: 0 });
});

test('a search finds a code or a description, whatever the case and the order of the words', () => {
	assert.deepEqual(found(catalogue, 'GRAPH'), ['notes:graph:read']);
	assert.deepEqual(found(catalogue, 'see'), ['sessions:read']);
	assert.deepEqual(found(catalogue, 'read workspace'), [
		'workspace:units:read',
		'workspace:config:read',
		'workspace:read'
	]);
	// a word in the code and one in the description
	assert.deepEqual(found(catalogue, 'notes graph of'), ['notes:graph:read']);
	assert.deepEqual(found(catalogue, 'nothing such'), []);
	assert.deepEqual(found(PERMISSIONS, 'shells'), ['shells:read', 'shells:use']);
	// NOTE: only the permission itself: notifications answer nothing by themselves
	assert.deepEqual(found(PERMISSIONS, 'prompts answer'), ['sessions:answer']);
	assert.deepEqual(found(PERMISSIONS, 'notifications buttons'), ['push:manage']);
});

test('a code names its resource and its scope', () => {
	assert.equal(namespaceOf('workspace:units:read'), 'workspace');
	assert.equal(namespaceOf('sessions:read'), 'sessions');
	assert.equal(scopeOf('workspace:units:read'), 'workspace:units');
	assert.equal(scopeOf('sessions:read'), 'sessions');
	assert.equal(scopeOf('single'), 'single');
});

test('a list to read is grouped by scope, in the order given', () => {
	const groups = groupByScope(catalogue);
	assert.deepEqual(
		groups.map((g) => [g.scope, g.permissions.length]),
		[
			['sessions', 2],
			['workspace:units', 2],
			['workspace:config', 1],
			['workspace', 1],
			['notes:graph', 1]
		]
	);
	assert.deepEqual(groups[0].permissions, [catalogue[0], catalogue[1]]);
	assert.deepEqual(groupByScope([]), []);
	// what a token holds of the hub's catalogue, by resource
	const held = PERMISSIONS.filter((p) => p.code.endsWith(':read'));
	assert.equal(groupByScope(held).length, held.length);
});

test('a selection stays in the order of the catalogue, whatever the order of the clicks', () => {
	const order = ['a', 'b', 'c', 'd'];
	assert.deepEqual(toggled(order, ['c'], ['a'], true), ['a', 'c']);
	assert.deepEqual(toggled(order, ['a', 'c'], ['d', 'b'], true), order);
	assert.deepEqual(toggled(order, order, ['b', 'c'], false), ['a', 'd']);
	// picked again, dropped though not picked: nothing changes
	assert.deepEqual(toggled(order, ['a'], ['a'], true), ['a']);
	assert.deepEqual(toggled(order, ['a'], ['b'], false), ['a']);
	// what the catalogue does not list is not kept
	assert.deepEqual(toggled(order, ['a', 'gone'], ['b'], true), ['a', 'b']);
	const before = ['c'];
	toggled(order, before, ['a'], true);
	assert.deepEqual(before, ['c']);
});

test('a box over several permissions takes only what can be picked', () => {
	const codes = ['sessions:read', 'sessions:reply', 'sessions:stop'];
	const none = () => false;
	const noReply = (code: string) => code === 'sessions:reply';

	// nothing locked: the three states of a box over a subtree
	assert.deepEqual(boxState(codes, new Set(), none), {
		checked: false,
		indeterminate: false,
		picked: 0,
		open: codes
	});
	const some = boxState(codes, new Set(['sessions:read']), none);
	assert.deepEqual([some.checked, some.indeterminate, some.picked], [false, true, 1]);
	const all = boxState(codes, new Set(codes), none);
	assert.deepEqual([all.checked, all.indeterminate, all.picked], [true, false, 3]);

	// what the caller does not hold is never among what a click takes
	const open = ['sessions:read', 'sessions:stop'];
	assert.deepEqual(boxState(codes, new Set(), noReply).open, open);
	// once everything open is picked the box is checked, though one is missing
	const full = boxState(codes, new Set(open), noReply);
	assert.deepEqual([full.checked, full.indeterminate, full.picked], [true, false, 2]);
	const part = boxState(codes, new Set(['sessions:stop']), noReply);
	assert.deepEqual([part.checked, part.indeterminate], [false, true]);

	// nothing to pick: the box stays empty, and a click would take nothing
	const shut = boxState(codes, new Set(), () => true);
	assert.deepEqual([shut.checked, shut.indeterminate, shut.open], [false, false, []]);
	// a locked permission that is picked stays, and still leaves the rest to pick
	const held = boxState(codes, new Set(['sessions:reply']), noReply);
	assert.deepEqual([held.checked, held.indeterminate, held.picked], [false, true, 1]);
});
