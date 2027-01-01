import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	inTreeOrder,
	isGenerated,
	kindOf,
	pathHas,
	treeOf,
	unfolded
} from '../src/lib/review-tree.ts';

const files = (...paths: string[]) => paths.map((path) => ({ path }));
const lines = (rows: { name: string; depth: number; dir: boolean }[]) =>
	rows.map((r) => `${'  '.repeat(r.depth)}${r.name}${r.dir ? '/' : ''}`);

const SOME = files(
	'web/src/lib/dock.ts',
	'README.md',
	'web/src/lib/a/Row.svelte',
	'docs/panel.md',
	'web/tests/x10.test.ts',
	'web/tests/x9.test.ts',
	'web/src/lib/App.ts'
);

test('directories come first, each by its name, and one that holds only another is one with it', () => {
	assert.deepEqual(lines(treeOf(SOME)), [
		'docs/',
		'  panel.md',
		'web/',
		'  src/lib/',
		'    a/',
		'      Row.svelte',
		'    App.ts',
		'    dock.ts',
		'  tests/',
		'    x9.test.ts',
		'    x10.test.ts',
		'README.md'
	]);
});

test('a directory knows all of the files under it', () => {
	const web = treeOf(SOME).find((r) => r.path === 'web');
	assert.ok(web?.dir);
	assert.equal(web.items.length, 5);
	assert.equal(
		treeOf(SOME).find((r) => r.name === 'src/lib')?.path,
		'web/src/lib',
		'its path is the whole one'
	);
});

test('a folded directory hides what is under it, not its neighbours of the same beginning', () => {
	const rows = treeOf(files('a/x', 'a/b/y', 'ab/z'));
	assert.deepEqual(lines(unfolded(rows, (p) => p === 'a')), ['a/', 'ab/', '  z']);
	assert.deepEqual(lines(unfolded(rows, () => false)), lines(rows));
});

test('the diffs stand in the order of the tree', () => {
	assert.deepEqual(
		inTreeOrder(files('b.ts', 'a/z.ts', 'a.ts', 'a/b/c.ts')).map((f) => f.path),
		['a/b/c.ts', 'a/z.ts', 'a.ts', 'b.ts']
	);
	assert.deepEqual(inTreeOrder([]), []);
});

test('a filter takes every word, in any order and case', () => {
	assert.ok(pathHas('web/src/lib/Dock.svelte', 'dock LIB'));
	assert.ok(!pathHas('web/src/lib/Dock.svelte', 'dock docs'));
	assert.ok(pathHas('anything', '  '));
});

test('what programs write is told from what people do', () => {
	for (const path of [
		'Cargo.lock',
		'web/package-lock.json',
		'flake.lock',
		'a/app.min.js',
		'x.snap'
	])
		assert.ok(isGenerated(path), path);
	for (const path of ['src/lock.rs', 'block.ts', 'web/src/lib/locks.ts', 'map.ts'])
		assert.ok(!isGenerated(path), path);
});

test('what became of a file is one of three', () => {
	assert.deepEqual(['added', 'new', 'deleted', 'modified'].map(kindOf), [
		'new',
		'new',
		'deleted',
		'changed'
	]);
});
