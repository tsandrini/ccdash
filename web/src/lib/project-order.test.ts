import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isIn, keyOf, placed, put, rearranged } from './project-order.ts';

test('what a hand placed comes first, the rest after it as it comes', () => {
	const order = (items: string[], hand: string[]) => placed(items, (i) => i, hand);
	assert.deepEqual(order(['a', 'b', 'c', 'd'], ['c', 'a']), ['c', 'a', 'b', 'd']);
	assert.deepEqual(order(['a', 'b'], []), ['a', 'b']);
	// NOTE: a project that is gone keeps its place in the list, and takes none on the page
	assert.deepEqual(order(['a', 'b'], ['gone', 'b']), ['b', 'a']);
});

test('a key is put before another once, or at the end', () => {
	assert.deepEqual(put(['a', 'b', 'c'], 'c', 'a'), ['c', 'a', 'b']);
	assert.deepEqual(put(['a', 'b'], 'a', null), ['b', 'a']);
	assert.deepEqual(put(['a', 'b'], 'x', 'b'), ['a', 'x', 'b']);
	assert.deepEqual(put(['a', 'b'], 'x', 'gone'), ['a', 'b', 'x']);
});

test("a workspace's new order leaves the others' as they were", () => {
	assert.deepEqual(rearranged(['a/1', 'b/1', 'a/2'], 'a', ['a/2', 'a/3', 'a/1']), [
		'b/1',
		'a/2',
		'a/3',
		'a/1'
	]);
	// NOTE: `ab` is another workspace than `a`
	assert.equal(isIn('a', 'ab/1'), false);
	assert.equal(isIn('a', keyOf('a', null)), true);
});
